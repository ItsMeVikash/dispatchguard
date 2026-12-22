use std::path::Path;
use std::sync::Mutex;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};

use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use sha2::Sha256;
use thiserror::Error;

use crate::state::{
    ExecutionState, InvocationId, ResolutionOutcome, RetryDecision, TenantId, ToolId,
};

#[derive(Debug, Error)]
pub enum JournalError {
    #[error("journal unavailable")]
    Unavailable,
    #[error("journal operation failed")]
    Storage(#[source] rusqlite::Error),
    #[error("unresolved prior action")]
    GuardBlocked,
}

/// A local, synchronous journal. No raw arguments, results, or scope keys enter it.
pub struct SqliteJournal {
    connection: Mutex<Connection>,
    key_id: String,
    #[cfg(test)]
    full_next_write: AtomicBool,
}

pub struct DispatchRecord<'a> {
    pub invocation_id: &'a InvocationId,
    pub tenant_id: &'a TenantId,
    pub tool_id: &'a ToolId,
    pub scope_hmac: &'a [u8],
    pub arguments_hmac: &'a [u8],
    pub hmac_key_id: &'a str,
    pub effectful: bool,
    pub failure_unknown: bool,
}

impl SqliteJournal {
    pub fn open(path: &Path, key_id: &str) -> Result<Self, JournalError> {
        if key_id.is_empty() {
            return Err(JournalError::Unavailable);
        }
        let mut connection = Connection::open(path).map_err(JournalError::Storage)?;
        connection
            .execute_batch(
                "PRAGMA journal_mode=WAL;
                 PRAGMA synchronous=FULL;
                 PRAGMA foreign_keys=ON;
                 PRAGMA busy_timeout=0;
                 CREATE TABLE IF NOT EXISTS schema_meta(version INTEGER NOT NULL);
                 INSERT INTO schema_meta(version)
                   SELECT 1 WHERE NOT EXISTS(SELECT 1 FROM schema_meta);
                 CREATE TABLE IF NOT EXISTS key_verifier(
                   key_id TEXT PRIMARY KEY,
                   tag BLOB NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS invocations(
                   invocation_id TEXT PRIMARY KEY,
                   tenant_id TEXT NOT NULL,
                   tool_id TEXT NOT NULL,
                   scope_hmac BLOB NOT NULL,
                   arguments_hmac BLOB NOT NULL,
                   hmac_key_id TEXT NOT NULL,
                   effectful INTEGER NOT NULL,
                   failure_unknown INTEGER NOT NULL,
                   state TEXT NOT NULL,
                   retry_decision TEXT,
                   unknown_flag INTEGER NOT NULL DEFAULT 0,
                   created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                   finished_at TEXT
                 );
                 CREATE TABLE IF NOT EXISTS unresolved_actions(
                   id INTEGER PRIMARY KEY,
                   invocation_id TEXT NOT NULL UNIQUE REFERENCES invocations(invocation_id),
                   tenant_id TEXT NOT NULL,
                   tool_id TEXT NOT NULL,
                   scope_hmac BLOB NOT NULL,
                   status TEXT NOT NULL,
                   outcome TEXT,
                   actor_id TEXT,
                   created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                   resolved_at TEXT
                 );
                 CREATE INDEX IF NOT EXISTS unresolved_lookup
                   ON unresolved_actions(tenant_id, tool_id, scope_hmac, status);",
            )
            .map_err(JournalError::Storage)?;
        let version: i64 = connection
            .query_row("SELECT version FROM schema_meta LIMIT 1", [], |row| {
                row.get(0)
            })
            .map_err(JournalError::Storage)?;
        if version == 1 {
            let transaction = connection.transaction().map_err(JournalError::Storage)?;
            transaction
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS approval_nonces(
                       nonce TEXT PRIMARY KEY,
                       invocation_id TEXT NOT NULL,
                       used_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                     );
                     UPDATE schema_meta SET version=2 WHERE version=1;",
                )
                .map_err(JournalError::Storage)?;
            transaction.commit().map_err(JournalError::Storage)?;
        } else if version != 2 {
            return Err(JournalError::Unavailable);
        }
        let old_key_count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM invocations WHERE hmac_key_id<>?1",
                params![key_id],
                |row| row.get(0),
            )
            .map_err(JournalError::Storage)?;
        if old_key_count != 0 {
            return Err(JournalError::Unavailable);
        }
        Ok(Self {
            connection: Mutex::new(connection),
            key_id: key_id.to_owned(),
            #[cfg(test)]
            full_next_write: AtomicBool::new(false),
        })
    }

    #[cfg(test)]
    pub(crate) fn inject_full_next_write(&self) {
        self.full_next_write.store(true, Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) fn set_query_only(&self) -> Result<(), JournalError> {
        self.connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?
            .execute_batch("PRAGMA query_only=ON")
            .map_err(JournalError::Storage)
    }

    /// Commit DISPATCHING before the caller may issue a permit or start an adapter.
    pub fn record_dispatching(&self, record: &DispatchRecord<'_>) -> Result<(), JournalError> {
        self.record_dispatching_with_nonce(record, None)
    }

    /// Atomically consume an approval nonce and commit DISPATCHING.
    pub fn record_approved_dispatching(
        &self,
        record: &DispatchRecord<'_>,
        nonce: &str,
    ) -> Result<(), JournalError> {
        if nonce.is_empty() {
            return Err(JournalError::Unavailable);
        }
        self.record_dispatching_with_nonce(record, Some(nonce))
    }

    fn record_dispatching_with_nonce(
        &self,
        record: &DispatchRecord<'_>,
        nonce: Option<&str>,
    ) -> Result<(), JournalError> {
        #[cfg(test)]
        if self.full_next_write.swap(false, Ordering::AcqRel) {
            return Err(JournalError::Storage(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL),
                None,
            )));
        }
        if record.hmac_key_id != self.key_id {
            return Err(JournalError::Unavailable);
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(JournalError::Storage)?;
        let blocked: i64 = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM unresolved_actions
                   WHERE tenant_id=?1 AND tool_id=?2 AND scope_hmac=?3 AND status='OPEN')",
                params![record.tenant_id.0, record.tool_id.0, record.scope_hmac],
                |row| row.get(0),
            )
            .map_err(JournalError::Storage)?;
        if blocked != 0 {
            return Err(JournalError::GuardBlocked);
        }
        if let Some(nonce) = nonce {
            transaction
                .execute(
                    "INSERT INTO approval_nonces(nonce, invocation_id) VALUES (?1, ?2)",
                    params![nonce, record.invocation_id.0],
                )
                .map_err(JournalError::Storage)?;
        }
        transaction
            .execute(
                "INSERT INTO invocations(
                   invocation_id, tenant_id, tool_id, scope_hmac, arguments_hmac,
                   hmac_key_id, effectful, failure_unknown, state
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'DISPATCHING')",
                params![
                    record.invocation_id.0,
                    record.tenant_id.0,
                    record.tool_id.0,
                    record.scope_hmac,
                    record.arguments_hmac,
                    record.hmac_key_id,
                    record.effectful,
                    record.failure_unknown,
                ],
            )
            .map_err(JournalError::Storage)?;
        transaction.commit().map_err(JournalError::Storage)
    }

    /// Bind this journal to the host's secret key without persisting key material.
    pub fn verify_or_store_key(&self, key: &[u8]) -> Result<(), JournalError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let transaction = connection.transaction().map_err(JournalError::Storage)?;
        let mut statement = transaction
            .prepare("SELECT key_id, tag FROM key_verifier LIMIT 1")
            .map_err(JournalError::Storage)?;
        let mut rows = statement.query([]).map_err(JournalError::Storage)?;
        let existing = match rows.next().map_err(JournalError::Storage)? {
            Some(row) => Some((
                row.get::<_, String>(0).map_err(JournalError::Storage)?,
                row.get::<_, Vec<u8>>(1).map_err(JournalError::Storage)?,
            )),
            None => None,
        };
        drop(rows);
        drop(statement);
        let mut mac = Hmac::<Sha256>::new_from_slice(key).map_err(|_| JournalError::Unavailable)?;
        mac.update(b"dispatchguard-key-verifier-v1");
        match existing {
            Some((old_id, tag)) => {
                if old_id != self.key_id || mac.verify_slice(&tag).is_err() {
                    return Err(JournalError::Unavailable);
                }
            }
            None => {
                let tag = mac.finalize().into_bytes();
                transaction
                    .execute(
                        "INSERT INTO key_verifier(key_id, tag) VALUES (?1, ?2)",
                        params![self.key_id, tag.as_slice()],
                    )
                    .map_err(JournalError::Storage)?;
            }
        }
        transaction.commit().map_err(JournalError::Storage)
    }

    /// Persist a definitive or ambiguous result and its guard in one transaction.
    pub fn finalize(
        &self,
        invocation_id: &InvocationId,
        state: ExecutionState,
        retry: RetryDecision,
        needs_guard: bool,
    ) -> Result<(), JournalError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let transaction = connection.transaction().map_err(JournalError::Storage)?;
        let changed = transaction
            .execute(
                "UPDATE invocations SET state=?2, retry_decision=?3, unknown_flag=?4,
                   finished_at=CURRENT_TIMESTAMP
                 WHERE invocation_id=?1 AND state='DISPATCHING'",
                params![
                    invocation_id.0,
                    state.as_db_str(),
                    retry.as_db_str(),
                    state.is_unknown()
                ],
            )
            .map_err(JournalError::Storage)?;
        if changed != 1 {
            return Err(JournalError::Unavailable);
        }
        if needs_guard {
            transaction
                .execute(
                    "INSERT INTO unresolved_actions(
                       invocation_id, tenant_id, tool_id, scope_hmac, status
                     ) SELECT invocation_id, tenant_id, tool_id, scope_hmac, 'OPEN'
                       FROM invocations WHERE invocation_id=?1",
                    params![invocation_id.0],
                )
                .map_err(JournalError::Storage)?;
        }
        transaction.commit().map_err(JournalError::Storage)
    }

    /// Treat unfinished dispatches as unknown and create their replay blocks atomically.
    pub fn recover(&self) -> Result<usize, JournalError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let transaction = connection.transaction().map_err(JournalError::Storage)?;
        transaction
            .execute(
                "INSERT OR IGNORE INTO unresolved_actions(
                   invocation_id, tenant_id, tool_id, scope_hmac, status
                 ) SELECT invocation_id, tenant_id, tool_id, scope_hmac, 'OPEN'
                   FROM invocations WHERE state='DISPATCHING' AND effectful=1",
                [],
            )
            .map_err(JournalError::Storage)?;
        let count = transaction
            .execute(
                "UPDATE invocations SET state='UNKNOWN_AFTER_DISPATCH',
                   retry_decision='DENY_RETRY', unknown_flag=1, finished_at=CURRENT_TIMESTAMP
                 WHERE state='DISPATCHING'",
                [],
            )
            .map_err(JournalError::Storage)?;
        transaction.commit().map_err(JournalError::Storage)?;
        Ok(count)
    }

    pub fn has_unresolved(
        &self,
        tenant_id: &TenantId,
        tool_id: &ToolId,
        scope_hmac: &[u8],
    ) -> Result<bool, JournalError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let exists: i64 = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM unresolved_actions
                   WHERE tenant_id=?1 AND tool_id=?2 AND scope_hmac=?3 AND status='OPEN')",
                params![tenant_id.0, tool_id.0, scope_hmac],
                |row| row.get(0),
            )
            .map_err(JournalError::Storage)?;
        Ok(exists != 0)
    }

    pub fn unresolved_record_id(
        &self,
        invocation_id: &InvocationId,
    ) -> Result<Option<i64>, JournalError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        connection
            .query_row(
                "SELECT id FROM unresolved_actions WHERE invocation_id=?1 AND status='OPEN'",
                params![invocation_id.0],
                |row| row.get(0),
            )
            .optional()
            .map_err(JournalError::Storage)
    }

    pub fn has_invocation(&self, invocation_id: &InvocationId) -> Result<bool, JournalError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let exists: i64 = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM invocations WHERE invocation_id=?1)",
                params![invocation_id.0],
                |row| row.get(0),
            )
            .map_err(JournalError::Storage)?;
        Ok(exists != 0)
    }

    /// Resolve one tenant-owned guard and its open invocation state atomically.
    pub fn resolve(
        &self,
        record_id: i64,
        tenant_id: &TenantId,
        actor_id: &str,
        outcome: ResolutionOutcome,
    ) -> Result<bool, JournalError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let transaction = connection.transaction().map_err(JournalError::Storage)?;
        let changed = transaction
            .execute(
                "UPDATE unresolved_actions SET status='RESOLVED', outcome=?3,
                   actor_id=?4, resolved_at=CURRENT_TIMESTAMP
                 WHERE id=?1 AND tenant_id=?2 AND status='OPEN'",
                params![record_id, tenant_id.0, outcome.as_db_str(), actor_id],
            )
            .map_err(JournalError::Storage)?;
        if changed == 1 {
            transaction
                .execute(
                    "UPDATE invocations SET state=?2
                     WHERE invocation_id=(SELECT invocation_id FROM unresolved_actions WHERE id=?1)
                       AND state IN ('UNKNOWN_AFTER_DISPATCH', 'CANCELLED_AFTER_DISPATCH')",
                    params![record_id, outcome.as_state().as_db_str()],
                )
                .map_err(JournalError::Storage)?;
        }
        transaction.commit().map_err(JournalError::Storage)?;
        Ok(changed == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approved_dispatch_is_atomic_and_nonce_single_use() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let journal = SqliteJournal::open(&path, "key-1").unwrap();
        let tenant = TenantId("tenant".to_owned());
        let tool = ToolId("tool".to_owned());
        let first = InvocationId("approved-1".to_owned());
        let second = InvocationId("approved-2".to_owned());
        fn record<'a>(
            id: &'a InvocationId,
            tenant: &'a TenantId,
            tool: &'a ToolId,
        ) -> DispatchRecord<'a> {
            DispatchRecord {
                invocation_id: id,
                tenant_id: tenant,
                tool_id: tool,
                scope_hmac: &[1, 2],
                arguments_hmac: &[3, 4],
                hmac_key_id: "key-1",
                effectful: true,
                failure_unknown: true,
            }
        }
        journal
            .record_approved_dispatching(&record(&first, &tenant, &tool), "same-nonce")
            .unwrap();
        assert!(
            journal
                .record_approved_dispatching(&record(&second, &tenant, &tool), "same-nonce")
                .is_err()
        );
        let connection = Connection::open(&path).unwrap();
        let rows: i64 = connection
            .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
            .unwrap();
        let nonces: i64 = connection
            .query_row("SELECT COUNT(*) FROM approval_nonces", [], |row| row.get(0))
            .unwrap();
        assert_eq!((rows, nonces), (1, 1));
    }

    #[test]
    fn version_one_journal_migrates_nonce_ledger() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        drop(SqliteJournal::open(&path, "key-1").unwrap());
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch("DROP TABLE approval_nonces; UPDATE schema_meta SET version=1;")
            .unwrap();
        drop(connection);
        drop(SqliteJournal::open(&path, "key-1").unwrap());
        let connection = Connection::open(path).unwrap();
        let version: i64 = connection
            .query_row("SELECT version FROM schema_meta", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 2);
        connection
            .execute(
                "INSERT INTO approval_nonces(nonce, invocation_id) VALUES ('n', 'i')",
                [],
            )
            .unwrap();
    }

    #[test]
    fn dispatching_is_written_before_caller_continues() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let journal = SqliteJournal::open(&path, "key-1").unwrap();
        let record = DispatchRecord {
            invocation_id: &InvocationId("inv-1".to_owned()),
            tenant_id: &TenantId("tenant".to_owned()),
            tool_id: &ToolId("tool".to_owned()),
            scope_hmac: &[1, 2],
            arguments_hmac: &[3, 4],
            hmac_key_id: "key-1",
            effectful: true,
            failure_unknown: true,
        };
        journal.record_dispatching(&record).unwrap();
        let connection = Connection::open(path).unwrap();
        let state: String = connection
            .query_row(
                "SELECT state FROM invocations WHERE invocation_id='inv-1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(state, "DISPATCHING");
        assert!(journal.record_dispatching(&record).is_err());
    }

    #[test]
    fn recovery_preserves_unknown_and_guard() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let journal = SqliteJournal::open(&path, "key-1").unwrap();
        let invocation_id = InvocationId("inv-2".to_owned());
        let tenant_id = TenantId("tenant".to_owned());
        let tool_id = ToolId("tool".to_owned());
        journal
            .record_dispatching(&DispatchRecord {
                invocation_id: &invocation_id,
                tenant_id: &tenant_id,
                tool_id: &tool_id,
                scope_hmac: &[1, 2],
                arguments_hmac: &[3, 4],
                hmac_key_id: "key-1",
                effectful: true,
                failure_unknown: true,
            })
            .unwrap();
        assert_eq!(journal.recover().unwrap(), 1);
        assert_eq!(journal.recover().unwrap(), 0);
        assert!(
            journal
                .has_unresolved(&tenant_id, &tool_id, &[1, 2])
                .unwrap()
        );
        let connection = Connection::open(path).unwrap();
        let (state, unknown): (String, bool) = connection
            .query_row(
                "SELECT state, unknown_flag FROM invocations WHERE invocation_id='inv-2'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(state, "UNKNOWN_AFTER_DISPATCH");
        assert!(unknown);
    }

    #[test]
    fn locked_journal_fails_before_dispatch_record() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let journal = SqliteJournal::open(&path, "key-1").unwrap();
        let locker = Connection::open(&path).unwrap();
        locker.execute_batch("BEGIN IMMEDIATE").unwrap();
        let record = DispatchRecord {
            invocation_id: &InvocationId("locked".to_owned()),
            tenant_id: &TenantId("tenant".to_owned()),
            tool_id: &ToolId("tool".to_owned()),
            scope_hmac: &[1],
            arguments_hmac: &[2],
            hmac_key_id: "key-1",
            effectful: true,
            failure_unknown: true,
        };
        assert!(journal.record_dispatching(&record).is_err());
        assert!(
            journal
                .record_approved_dispatching(&record, "locked-nonce")
                .is_err()
        );
        locker.execute_batch("ROLLBACK").unwrap();
        let count: (i64, i64) = locker
            .query_row(
                "SELECT (SELECT COUNT(*) FROM invocations),
                        (SELECT COUNT(*) FROM approval_nonces)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(count, (0, 0));
    }

    #[test]
    fn read_only_journal_fails_before_dispatch_record() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let journal = SqliteJournal::open(&path, "key-1").unwrap();
        journal
            .connection
            .lock()
            .unwrap()
            .execute_batch("PRAGMA query_only=ON")
            .unwrap();
        let record = DispatchRecord {
            invocation_id: &InvocationId("readonly".to_owned()),
            tenant_id: &TenantId("tenant".to_owned()),
            tool_id: &ToolId("tool".to_owned()),
            scope_hmac: &[1],
            arguments_hmac: &[2],
            hmac_key_id: "key-1",
            effectful: true,
            failure_unknown: true,
        };
        assert!(journal.record_dispatching(&record).is_err());
        assert!(
            journal
                .record_approved_dispatching(&record, "read-only-nonce")
                .is_err()
        );
        let reader = Connection::open(path).unwrap();
        let count: (i64, i64) = reader
            .query_row(
                "SELECT (SELECT COUNT(*) FROM invocations),
                        (SELECT COUNT(*) FROM approval_nonces)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(count, (0, 0));
    }

    #[test]
    fn full_journal_fails_before_dispatch_record() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let journal = SqliteJournal::open(&path, "key-1").unwrap();
        journal
            .connection
            .lock()
            .unwrap()
            .execute_batch("PRAGMA max_page_count=1")
            .unwrap();
        let large_test_blob = vec![0_u8; 1_000_000];
        let record = DispatchRecord {
            invocation_id: &InvocationId("full".to_owned()),
            tenant_id: &TenantId("tenant".to_owned()),
            tool_id: &ToolId("tool".to_owned()),
            scope_hmac: &[1],
            arguments_hmac: &large_test_blob,
            hmac_key_id: "key-1",
            effectful: true,
            failure_unknown: true,
        };
        assert!(journal.record_dispatching(&record).is_err());
        assert!(
            journal
                .record_approved_dispatching(&record, "full-nonce")
                .is_err()
        );
        let reader = Connection::open(path).unwrap();
        let count: (i64, i64) = reader
            .query_row(
                "SELECT (SELECT COUNT(*) FROM invocations),
                        (SELECT COUNT(*) FROM approval_nonces)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(count, (0, 0));
    }

    #[test]
    fn different_hmac_key_or_id_fails_closed_on_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let journal = SqliteJournal::open(&path, "key-1").unwrap();
        journal.verify_or_store_key(&[7; 32]).unwrap();
        drop(journal);

        let same_id = SqliteJournal::open(&path, "key-1").unwrap();
        assert!(same_id.verify_or_store_key(&[8; 32]).is_err());
        assert!(same_id.verify_or_store_key(&[7; 32]).is_ok());
        drop(same_id);

        let different_id = SqliteJournal::open(&path, "key-2").unwrap();
        assert!(different_id.verify_or_store_key(&[7; 32]).is_err());
    }
}
