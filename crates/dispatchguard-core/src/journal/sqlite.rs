use std::path::Path;
use std::sync::Mutex;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};

use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use sha2::Sha256;
use thiserror::Error;
use uuid::Uuid;

use crate::audit::EncryptedAuditEvent;
use crate::fingerprint::{ContractDigest, ContractHashes};
use crate::idempotency::IdempotencyBinding;
use crate::state::{
    ExecutionState, InvocationId, ResolutionOutcome, RetryDecision, TenantId, ToolId,
};

/// Test-build checkpoint. A child process announces the point and waits to be
/// killed by the parent, so SQLite recovery is tested at the transaction edge.
#[cfg(feature = "fault-injection")]
fn crash_checkpoint(point: &str) {
    use std::io::Write;

    if std::env::var("DG_JOURNAL_CHECKPOINT").ok().as_deref() == Some(point) {
        let mut stdout = std::io::stdout();
        let _ = writeln!(stdout, "JOURNAL_CHECKPOINT_READY:{point}");
        let _ = stdout.flush();
        let mut input = String::new();
        let _ = std::io::stdin().read_line(&mut input);
    }
}

#[cfg(feature = "fault-injection")]
fn injected_write_failure(point: &str) -> Result<(), JournalError> {
    if std::env::var("DG_JOURNAL_FAIL_AT").ok().as_deref() != Some(point) {
        return Ok(());
    }
    let sqlite_code = match std::env::var("DG_JOURNAL_FAIL_KIND").ok().as_deref() {
        Some("FULL") => rusqlite::ffi::SQLITE_FULL,
        Some("READONLY") => rusqlite::ffi::SQLITE_READONLY,
        Some("BUSY") => rusqlite::ffi::SQLITE_BUSY,
        _ => return Err(JournalError::Unavailable),
    };
    Err(JournalError::Storage(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(sqlite_code),
        None,
    )))
}

#[derive(Debug, Error)]
pub enum JournalError {
    #[error("journal unavailable")]
    Unavailable,
    #[error("journal operation failed")]
    Storage(#[source] rusqlite::Error),
    #[error("unresolved prior action")]
    GuardBlocked,
    #[error("contract drift blocks dispatch")]
    DriftBlocked,
    #[error("idempotency key conflicts with prior arguments")]
    IdempotencyConflict,
}

/// A local, synchronous journal. No raw arguments, results, or scope keys enter it.
pub struct SqliteJournal {
    connection: Mutex<Connection>,
    key_id: String,
    #[cfg(test)]
    full_next_write: AtomicBool,
    #[cfg(test)]
    fail_next_unresolved_lookup: AtomicBool,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractPin {
    pub hashes: ContractHashes,
    pub contract_version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryableJournalState {
    FailedPreDispatch,
    FailedReported,
    UnknownAfterDispatch,
}

fn retry_state_from_db(value: &str) -> Result<RetryableJournalState, JournalError> {
    match value {
        "FAILED_PRE_DISPATCH" => Ok(RetryableJournalState::FailedPreDispatch),
        "FAILED_REPORTED" => Ok(RetryableJournalState::FailedReported),
        "UNKNOWN_AFTER_DISPATCH" => Ok(RetryableJournalState::UnknownAfterDispatch),
        _ => Err(JournalError::Unavailable),
    }
}

fn budgeted_audit_bytes(event: &EncryptedAuditEvent) -> Result<i64, JournalError> {
    let total = event
        .ciphertext
        .len()
        .checked_add(event.nonce.len())
        .and_then(|size| size.checked_add(36))
        .and_then(|size| size.checked_add(event.tenant_id.0.len()))
        .and_then(|size| size.checked_add(event.key_id.len()))
        .ok_or(JournalError::Unavailable)?;
    i64::try_from(total).map_err(|_| JournalError::Unavailable)
}

fn digest_from_row(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<ContractDigest> {
    let bytes: Vec<u8> = row.get(index)?;
    let bytes: [u8; 32] = bytes.try_into().map_err(|_| {
        rusqlite::Error::InvalidColumnType(
            index,
            "contract_hash".into(),
            rusqlite::types::Type::Blob,
        )
    })?;
    Ok(ContractDigest::from_bytes(bytes))
}

fn pin_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ContractPin> {
    Ok(ContractPin {
        hashes: ContractHashes {
            server_structural_hash: digest_from_row(row, 0)?,
            server_semantic_hash: digest_from_row(row, 1)?,
            local_contract_hash: digest_from_row(row, 2)?,
        },
        contract_version: row.get(3)?,
    })
}

fn insert_audit_in_transaction(
    transaction: &Transaction<'_>,
    audit: &EncryptedAuditEvent,
    key_id: &str,
) -> Result<(), JournalError> {
    if audit.key_id != key_id {
        return Err(JournalError::Unavailable);
    }
    let encrypted_bytes = budgeted_audit_bytes(audit)?;
    let pending_bytes: i64 = transaction
        .query_row(
            "SELECT COALESCE(SUM(encrypted_bytes), 0) FROM audit_spool",
            [],
            |row| row.get(0),
        )
        .map_err(JournalError::Storage)?;
    if pending_bytes
        .checked_add(encrypted_bytes)
        .is_none_or(|total| total > 16 * 1024 * 1024)
    {
        return Err(JournalError::Unavailable);
    }
    transaction
        .execute(
            "INSERT INTO audit_spool(
               event_id, tenant_id, key_id, nonce, ciphertext, encrypted_bytes
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                audit.event_id.to_string(),
                audit.tenant_id.0,
                audit.key_id,
                audit.nonce.as_slice(),
                audit.ciphertext,
                encrypted_bytes,
            ],
        )
        .map_err(JournalError::Storage)?;
    Ok(())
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
        let mut version: i64 = connection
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
            version = 2;
        }
        if version == 2 {
            let transaction = connection.transaction().map_err(JournalError::Storage)?;
            transaction
                .execute_batch(
                    "CREATE TABLE audit_spool(
                       event_id TEXT PRIMARY KEY,
                       tenant_id TEXT NOT NULL,
                       key_id TEXT NOT NULL,
                       nonce BLOB NOT NULL CHECK(length(nonce)=24),
                       ciphertext BLOB NOT NULL,
                       encrypted_bytes INTEGER NOT NULL,
                       created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                     );
                     CREATE INDEX audit_spool_tenant_order
                       ON audit_spool(tenant_id, created_at, event_id);
                     CREATE TABLE dispatch_attempts(
                       attempt_id TEXT PRIMARY KEY,
                       invocation_id TEXT NOT NULL REFERENCES invocations(invocation_id),
                       attempt_number INTEGER NOT NULL CHECK(attempt_number>0),
                       state TEXT NOT NULL,
                       idempotency_hmac BLOB,
                       created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                       finished_at TEXT,
                       UNIQUE(invocation_id, attempt_number)
                     );
                     UPDATE schema_meta SET version=3 WHERE version=2;",
                )
                .map_err(JournalError::Storage)?;
            transaction.commit().map_err(JournalError::Storage)?;
            version = 3;
        }
        if version == 3 {
            let transaction = connection.transaction().map_err(JournalError::Storage)?;
            transaction
                .execute_batch(
                    "CREATE TABLE contract_pins(
                       tenant_id TEXT NOT NULL,
                       tool_id TEXT NOT NULL,
                       structural_hash BLOB NOT NULL CHECK(length(structural_hash)=32),
                       semantic_hash BLOB NOT NULL CHECK(length(semantic_hash)=32),
                       local_hash BLOB NOT NULL CHECK(length(local_hash)=32),
                       contract_version TEXT NOT NULL,
                       updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                       PRIMARY KEY(tenant_id, tool_id)
                     );
                     CREATE TABLE contract_reviews(
                       review_id TEXT PRIMARY KEY,
                       tenant_id TEXT NOT NULL,
                       tool_id TEXT NOT NULL,
                       reviewer_id TEXT NOT NULL,
                       structural_hash BLOB NOT NULL,
                       semantic_hash BLOB NOT NULL,
                       local_hash BLOB NOT NULL,
                       contract_version TEXT NOT NULL,
                       reviewed_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                     );
                     UPDATE schema_meta SET version=4 WHERE version=3;",
                )
                .map_err(JournalError::Storage)?;
            transaction.commit().map_err(JournalError::Storage)?;
            version = 4;
        }
        if version == 4 {
            let transaction = connection.transaction().map_err(JournalError::Storage)?;
            transaction
                .execute_batch(
                    "ALTER TABLE dispatch_attempts
                       ADD COLUMN canonical_arguments_hmac BLOB;
                     CREATE INDEX dispatch_attempts_key_lookup
                       ON dispatch_attempts(idempotency_hmac);
                     UPDATE schema_meta SET version=5 WHERE version=4;",
                )
                .map_err(JournalError::Storage)?;
            transaction.commit().map_err(JournalError::Storage)?;
        } else if version != 5 {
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
            #[cfg(test)]
            fail_next_unresolved_lookup: AtomicBool::new(false),
        })
    }

    #[cfg(test)]
    pub(crate) fn inject_full_next_write(&self) {
        self.full_next_write.store(true, Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) fn inject_unresolved_lookup_failure(&self) {
        self.fail_next_unresolved_lookup
            .store(true, Ordering::Release);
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
        self.record_dispatching_with_nonce(record, None, None, None, None)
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
        self.record_dispatching_with_nonce(record, Some(nonce), None, None, None)
    }

    pub fn record_dispatching_with_audit(
        &self,
        record: &DispatchRecord<'_>,
        audit: &EncryptedAuditEvent,
    ) -> Result<(), JournalError> {
        self.record_dispatching_with_nonce(record, None, Some(audit), None, None)
    }

    pub fn record_approved_dispatching_with_audit(
        &self,
        record: &DispatchRecord<'_>,
        nonce: &str,
        audit: &EncryptedAuditEvent,
    ) -> Result<(), JournalError> {
        if nonce.is_empty() {
            return Err(JournalError::Unavailable);
        }
        self.record_dispatching_with_nonce(record, Some(nonce), Some(audit), None, None)
    }

    pub fn record_mcp_dispatching_with_audit(
        &self,
        record: &DispatchRecord<'_>,
        nonce: Option<&str>,
        audit: &EncryptedAuditEvent,
        expected_pin: &ContractPin,
        idempotency: Option<&IdempotencyBinding>,
    ) -> Result<(), JournalError> {
        self.record_dispatching_with_nonce(
            record,
            nonce,
            Some(audit),
            Some(expected_pin),
            idempotency,
        )
    }

    fn record_dispatching_with_nonce(
        &self,
        record: &DispatchRecord<'_>,
        nonce: Option<&str>,
        audit: Option<&EncryptedAuditEvent>,
        expected_pin: Option<&ContractPin>,
        idempotency: Option<&IdempotencyBinding>,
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
        if let Some(expected_pin) = expected_pin {
            let current = transaction
                .query_row(
                    "SELECT structural_hash, semantic_hash, local_hash, contract_version
                     FROM contract_pins WHERE tenant_id=?1 AND tool_id=?2",
                    params![record.tenant_id.0, record.tool_id.0],
                    pin_from_row,
                )
                .optional()
                .map_err(JournalError::Storage)?;
            if current.as_ref() != Some(expected_pin) {
                return Err(JournalError::DriftBlocked);
            }
        }
        let idempotency_tag = idempotency.map(IdempotencyBinding::journal_tag);
        if let Some(binding) = idempotency {
            let conflicting: i64 = transaction
                .query_row(
                    "SELECT EXISTS(
                       SELECT 1 FROM dispatch_attempts
                       WHERE idempotency_hmac=?1
                         AND canonical_arguments_hmac<>?2
                     )",
                    params![
                        idempotency_tag.as_ref().map(|value| value.as_slice()),
                        binding.arguments_hmac().as_slice(),
                    ],
                    |row| row.get(0),
                )
                .map_err(JournalError::Storage)?;
            if conflicting != 0 {
                return Err(JournalError::IdempotencyConflict);
            }
        }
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
        #[cfg(feature = "fault-injection")]
        crash_checkpoint("dispatch:after-guard");
        if let Some(nonce) = nonce {
            transaction
                .execute(
                    "INSERT INTO approval_nonces(nonce, invocation_id) VALUES (?1, ?2)",
                    params![nonce, record.invocation_id.0],
                )
                .map_err(JournalError::Storage)?;
            #[cfg(feature = "fault-injection")]
            crash_checkpoint("dispatch:after-nonce");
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
        transaction
            .execute(
                "INSERT INTO dispatch_attempts(
                   attempt_id, invocation_id, attempt_number, state,
                   idempotency_hmac, canonical_arguments_hmac
                 ) VALUES (?1, ?2, 1, 'DISPATCHING', ?3, ?4)",
                params![
                    format!("{}:1", record.invocation_id.0),
                    record.invocation_id.0,
                    idempotency_tag.as_ref().map(|value| value.as_slice()),
                    idempotency.map(|value| value.arguments_hmac().as_slice()),
                ],
            )
            .map_err(JournalError::Storage)?;
        #[cfg(feature = "fault-injection")]
        crash_checkpoint("dispatch:after-insert");
        if let Some(audit) = audit {
            if audit.tenant_id != *record.tenant_id {
                return Err(JournalError::Unavailable);
            }
            insert_audit_in_transaction(&transaction, audit, &self.key_id)?;
            #[cfg(feature = "fault-injection")]
            crash_checkpoint("dispatch:after-audit");
        }
        #[cfg(feature = "fault-injection")]
        injected_write_failure("dispatch:before-commit")?;
        transaction.commit().map_err(JournalError::Storage)
    }

    /// Issue the next attempt only for an already-unknown invocation. Its own
    /// unresolved guard remains open throughout this transaction.
    pub fn record_mcp_retry_dispatching(
        &self,
        record: &DispatchRecord<'_>,
        expected_pin: &ContractPin,
        idempotency: &IdempotencyBinding,
        attempt_number: u32,
        require_guard: bool,
        audit: &EncryptedAuditEvent,
    ) -> Result<(), JournalError> {
        if attempt_number < 2
            || record.hmac_key_id != self.key_id
            || audit.tenant_id != *record.tenant_id
        {
            return Err(JournalError::Unavailable);
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(JournalError::Storage)?;
        let current_pin = transaction
            .query_row(
                "SELECT structural_hash, semantic_hash, local_hash, contract_version
                 FROM contract_pins WHERE tenant_id=?1 AND tool_id=?2",
                params![record.tenant_id.0, record.tool_id.0],
                pin_from_row,
            )
            .optional()
            .map_err(JournalError::Storage)?;
        if current_pin.as_ref() != Some(expected_pin) {
            return Err(JournalError::DriftBlocked);
        }
        let (state, scope, tenant, tool): (String, Vec<u8>, String, String) = transaction
            .query_row(
                "SELECT state, scope_hmac, tenant_id, tool_id FROM invocations
                 WHERE invocation_id=?1",
                params![record.invocation_id.0],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .map_err(JournalError::Storage)?;
        retry_state_from_db(&state)?;
        if scope != record.scope_hmac || tenant != record.tenant_id.0 || tool != record.tool_id.0 {
            return Err(JournalError::Unavailable);
        }
        let guard: i64 = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM unresolved_actions
                   WHERE invocation_id=?1 AND tenant_id=?2 AND tool_id=?3
                     AND scope_hmac=?4 AND status='OPEN')",
                params![
                    record.invocation_id.0,
                    record.tenant_id.0,
                    record.tool_id.0,
                    record.scope_hmac,
                ],
                |row| row.get(0),
            )
            .map_err(JournalError::Storage)?;
        if (guard == 1) != require_guard {
            return Err(JournalError::GuardBlocked);
        }
        let (last_number, last_tag, last_arguments): (i64, Vec<u8>, Vec<u8>) = transaction
            .query_row(
                "SELECT attempt_number, idempotency_hmac, canonical_arguments_hmac
                 FROM dispatch_attempts WHERE invocation_id=?1
                 ORDER BY attempt_number DESC LIMIT 1",
                params![record.invocation_id.0],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .map_err(JournalError::Storage)?;
        if last_number.checked_add(1) != Some(i64::from(attempt_number))
            || last_tag != idempotency.journal_tag()
            || last_arguments != idempotency.arguments_hmac()
        {
            return Err(JournalError::IdempotencyConflict);
        }
        transaction
            .execute(
                "UPDATE invocations SET state='DISPATCHING', retry_decision=NULL,
                   unknown_flag=0, finished_at=NULL WHERE invocation_id=?1",
                params![record.invocation_id.0],
            )
            .map_err(JournalError::Storage)?;
        transaction
            .execute(
                "INSERT INTO dispatch_attempts(
                   attempt_id, invocation_id, attempt_number, state,
                   idempotency_hmac, canonical_arguments_hmac
                 ) VALUES (?1, ?2, ?3, 'DISPATCHING', ?4, ?5)",
                params![
                    format!("{}:{attempt_number}", record.invocation_id.0),
                    record.invocation_id.0,
                    attempt_number,
                    idempotency.journal_tag().as_slice(),
                    idempotency.arguments_hmac().as_slice(),
                ],
            )
            .map_err(JournalError::Storage)?;
        insert_audit_in_transaction(&transaction, audit, &self.key_id)?;
        #[cfg(feature = "fault-injection")]
        crash_checkpoint("retry:after-audit");
        transaction.commit().map_err(JournalError::Storage)
    }

    pub fn retryable_state(
        &self,
        invocation_id: &InvocationId,
    ) -> Result<RetryableJournalState, JournalError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let state: String = connection
            .query_row(
                "SELECT state FROM invocations WHERE invocation_id=?1 AND retry_decision='ALLOW_RETRY'",
                params![invocation_id.0],
                |row| row.get(0),
            )
            .map_err(JournalError::Storage)?;
        retry_state_from_db(&state)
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
        transaction
            .execute(
                "UPDATE dispatch_attempts SET state=?2, finished_at=CURRENT_TIMESTAMP
                 WHERE invocation_id=?1 AND state='DISPATCHING'",
                params![invocation_id.0, state.as_db_str()],
            )
            .map_err(JournalError::Storage)?;
        #[cfg(feature = "fault-injection")]
        crash_checkpoint("finalize:after-update");
        if needs_guard {
            transaction
                .execute(
                    "INSERT OR IGNORE INTO unresolved_actions(
                       invocation_id, tenant_id, tool_id, scope_hmac, status
                     ) SELECT invocation_id, tenant_id, tool_id, scope_hmac, 'OPEN'
                       FROM invocations WHERE invocation_id=?1",
                    params![invocation_id.0],
                )
                .map_err(JournalError::Storage)?;
            #[cfg(feature = "fault-injection")]
            crash_checkpoint("finalize:after-guard");
        } else if state == ExecutionState::Succeeded {
            transaction
                .execute(
                    "UPDATE unresolved_actions SET status='RESOLVED',
                       outcome='APPLIED', actor_id='core-retry',
                       resolved_at=CURRENT_TIMESTAMP
                     WHERE invocation_id=?1 AND status='OPEN'",
                    params![invocation_id.0],
                )
                .map_err(JournalError::Storage)?;
        }
        #[cfg(feature = "fault-injection")]
        injected_write_failure("finalize:before-commit")?;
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
        #[cfg(feature = "fault-injection")]
        crash_checkpoint("recover:after-guard");
        let count = transaction
            .execute(
                "UPDATE invocations SET state='UNKNOWN_AFTER_DISPATCH',
                   retry_decision='DENY_RETRY', unknown_flag=1, finished_at=CURRENT_TIMESTAMP
                 WHERE state='DISPATCHING'",
                [],
            )
            .map_err(JournalError::Storage)?;
        transaction
            .execute(
                "UPDATE dispatch_attempts SET state='UNKNOWN_AFTER_DISPATCH',
                   finished_at=CURRENT_TIMESTAMP WHERE state='DISPATCHING'",
                [],
            )
            .map_err(JournalError::Storage)?;
        #[cfg(feature = "fault-injection")]
        crash_checkpoint("recover:after-update");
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
        #[cfg(test)]
        if self
            .fail_next_unresolved_lookup
            .swap(false, Ordering::AcqRel)
        {
            return Err(JournalError::Unavailable);
        }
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

    /// Return a bounded tenant-local batch without deleting it. Repeated drains
    /// intentionally return the same event IDs until the host acknowledges them.
    pub fn drain_audit(
        &self,
        tenant_id: &TenantId,
        limit: usize,
    ) -> Result<Vec<EncryptedAuditEvent>, JournalError> {
        if !(1..=1_000).contains(&limit) {
            return Err(JournalError::Unavailable);
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let mut statement = connection
            .prepare(
                "SELECT event_id, tenant_id, key_id, nonce, ciphertext
                 FROM audit_spool WHERE tenant_id=?1
                 ORDER BY created_at, event_id LIMIT ?2",
            )
            .map_err(JournalError::Storage)?;
        let rows = statement
            .query_map(params![tenant_id.0, limit as i64], |row| {
                let event_id: String = row.get(0)?;
                let nonce: Vec<u8> = row.get(3)?;
                let event_id = Uuid::parse_str(&event_id).map_err(|_| {
                    rusqlite::Error::InvalidColumnType(
                        0,
                        "event_id".to_owned(),
                        rusqlite::types::Type::Text,
                    )
                })?;
                let nonce: [u8; 24] = nonce.try_into().map_err(|_| {
                    rusqlite::Error::InvalidColumnType(
                        3,
                        "nonce".to_owned(),
                        rusqlite::types::Type::Blob,
                    )
                })?;
                Ok(EncryptedAuditEvent {
                    event_id,
                    tenant_id: TenantId(row.get(1)?),
                    key_id: row.get(2)?,
                    nonce,
                    ciphertext: row.get(4)?,
                })
            })
            .map_err(JournalError::Storage)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(JournalError::Storage)
    }

    pub fn ack_audit(
        &self,
        tenant_id: &TenantId,
        event_ids: &[Uuid],
    ) -> Result<usize, JournalError> {
        if event_ids.len() > 1_000 {
            return Err(JournalError::Unavailable);
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let transaction = connection.transaction().map_err(JournalError::Storage)?;
        let mut removed = 0;
        for event_id in event_ids {
            removed += transaction
                .execute(
                    "DELETE FROM audit_spool WHERE tenant_id=?1 AND event_id=?2",
                    params![tenant_id.0, event_id.to_string()],
                )
                .map_err(JournalError::Storage)?;
        }
        transaction.commit().map_err(JournalError::Storage)?;
        Ok(removed)
    }

    pub fn audit_health(&self) -> Result<(u64, u64), JournalError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let (count, bytes): (i64, i64) = connection
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(encrypted_bytes), 0) FROM audit_spool",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(JournalError::Storage)?;
        Ok((
            u64::try_from(count).map_err(|_| JournalError::Unavailable)?,
            u64::try_from(bytes).map_err(|_| JournalError::Unavailable)?,
        ))
    }

    /// A post-dispatch event is best effort from the caller's perspective.
    /// The caller retains its execution result if this durable write fails.
    pub fn append_audit(&self, audit: &EncryptedAuditEvent) -> Result<(), JournalError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(JournalError::Storage)?;
        insert_audit_in_transaction(&transaction, audit, &self.key_id)?;
        transaction.commit().map_err(JournalError::Storage)
    }

    pub fn contract_pin(
        &self,
        tenant_id: &TenantId,
        tool_id: &ToolId,
    ) -> Result<Option<ContractPin>, JournalError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        connection
            .query_row(
                "SELECT structural_hash, semantic_hash, local_hash, contract_version
                 FROM contract_pins WHERE tenant_id=?1 AND tool_id=?2",
                params![tenant_id.0, tool_id.0],
                pin_from_row,
            )
            .optional()
            .map_err(JournalError::Storage)
    }

    /// Persist only the exact reviewed observation. A stale expected pin or a
    /// full audit spool rolls back the pin and append-only review row together.
    pub fn review_contract_pin(
        &self,
        tenant_id: &TenantId,
        tool_id: &ToolId,
        expected: Option<&ContractPin>,
        observed: &ContractPin,
        reviewer_id: &str,
        audit: &EncryptedAuditEvent,
    ) -> Result<bool, JournalError> {
        if tenant_id.0.is_empty()
            || tool_id.0.is_empty()
            || reviewer_id.is_empty()
            || observed.contract_version.is_empty()
            || audit.tenant_id != *tenant_id
        {
            return Err(JournalError::Unavailable);
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| JournalError::Unavailable)?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(JournalError::Storage)?;
        let current = transaction
            .query_row(
                "SELECT structural_hash, semantic_hash, local_hash, contract_version
                 FROM contract_pins WHERE tenant_id=?1 AND tool_id=?2",
                params![tenant_id.0, tool_id.0],
                pin_from_row,
            )
            .optional()
            .map_err(JournalError::Storage)?;
        if current.as_ref() != expected {
            return Ok(false);
        }
        transaction
            .execute(
                "INSERT INTO contract_pins(
                   tenant_id, tool_id, structural_hash, semantic_hash, local_hash,
                   contract_version
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(tenant_id, tool_id) DO UPDATE SET
                   structural_hash=excluded.structural_hash,
                   semantic_hash=excluded.semantic_hash,
                   local_hash=excluded.local_hash,
                   contract_version=excluded.contract_version,
                   updated_at=CURRENT_TIMESTAMP",
                params![
                    tenant_id.0,
                    tool_id.0,
                    observed.hashes.server_structural_hash.as_bytes().as_slice(),
                    observed.hashes.server_semantic_hash.as_bytes().as_slice(),
                    observed.hashes.local_contract_hash.as_bytes().as_slice(),
                    observed.contract_version,
                ],
            )
            .map_err(JournalError::Storage)?;
        transaction
            .execute(
                "INSERT INTO contract_reviews(
                   review_id, tenant_id, tool_id, reviewer_id,
                   structural_hash, semantic_hash, local_hash, contract_version
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    Uuid::new_v4().to_string(),
                    tenant_id.0,
                    tool_id.0,
                    reviewer_id,
                    observed.hashes.server_structural_hash.as_bytes().as_slice(),
                    observed.hashes.server_semantic_hash.as_bytes().as_slice(),
                    observed.hashes.local_contract_hash.as_bytes().as_slice(),
                    observed.contract_version,
                ],
            )
            .map_err(JournalError::Storage)?;
        insert_audit_in_transaction(&transaction, audit, &self.key_id)?;
        transaction.commit().map_err(JournalError::Storage)?;
        Ok(true)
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
        #[cfg(feature = "fault-injection")]
        crash_checkpoint("resolve:after-update");
        if changed == 1 {
            transaction
                .execute(
                    "UPDATE invocations SET state=?2
                     WHERE invocation_id=(SELECT invocation_id FROM unresolved_actions WHERE id=?1)
                       AND state IN ('UNKNOWN_AFTER_DISPATCH', 'CANCELLED_AFTER_DISPATCH')",
                    params![record_id, outcome.as_state().as_db_str()],
                )
                .map_err(JournalError::Storage)?;
            #[cfg(feature = "fault-injection")]
            crash_checkpoint("resolve:after-invocation-update");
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
            .execute_batch(
                "DROP TABLE approval_nonces;
                 DROP TABLE audit_spool;
                 DROP TABLE dispatch_attempts;
                 DROP TABLE contract_pins;
                 DROP TABLE contract_reviews;
                 UPDATE schema_meta SET version=1;",
            )
            .unwrap();
        drop(connection);
        drop(SqliteJournal::open(&path, "key-1").unwrap());
        let connection = Connection::open(path).unwrap();
        let version: i64 = connection
            .query_row("SELECT version FROM schema_meta", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 5);
        connection
            .execute(
                "INSERT INTO approval_nonces(nonce, invocation_id) VALUES ('n', 'i')",
                [],
            )
            .unwrap();
    }

    #[test]
    fn version_two_audit_migration_rolls_back_on_schema_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        drop(SqliteJournal::open(&path, "key-1").unwrap());
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "DROP TABLE audit_spool;
                 DROP TABLE dispatch_attempts;
                 DROP TABLE contract_pins;
                 DROP TABLE contract_reviews;
                 UPDATE schema_meta SET version=2;
                 CREATE TABLE audit_spool(bad_column TEXT);",
            )
            .unwrap();
        drop(connection);
        assert!(SqliteJournal::open(&path, "key-1").is_err());
        let connection = Connection::open(&path).unwrap();
        let version: i64 = connection
            .query_row("SELECT version FROM schema_meta", [], |row| row.get(0))
            .unwrap();
        let attempts: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='dispatch_attempts'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!((version, attempts), (2, 0));
    }

    #[test]
    fn bounded_audit_batch_measurement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let journal = SqliteJournal::open(&path, "key-1").unwrap();
        let tenant = TenantId("tenant".to_owned());
        for _ in 0..100 {
            journal
                .append_audit(&EncryptedAuditEvent {
                    event_id: Uuid::new_v4(),
                    tenant_id: tenant.clone(),
                    key_id: "key-1".to_owned(),
                    nonce: [1; 24],
                    ciphertext: vec![2; 933],
                })
                .unwrap();
        }
        let start = std::time::Instant::now();
        let batch = journal.drain_audit(&tenant, 100).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(batch.len(), 100);
        assert_eq!(journal.audit_health().unwrap(), (100, 100_400));
        eprintln!("audit drain 100 events: {} µs", elapsed.as_micros());
    }

    #[test]
    fn contract_pin_review_is_atomic_durable_and_tenant_scoped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let journal = SqliteJournal::open(&path, "key-1").unwrap();
        let tenant = TenantId("tenant-a".to_owned());
        let other = TenantId("tenant-b".to_owned());
        let tool = ToolId("server/tool".to_owned());
        let contract = crate::contract::ToolContract::from_json(
            br#"{"id":"server/tool","name":"tool","source_type":"MCP","source_id":"server","contract_version":"1","owner":"host","input_schema":true}"#,
        )
        .unwrap();
        let first = ContractPin {
            hashes: crate::fingerprint::compute_contract_hashes(&contract).unwrap(),
            contract_version: "1".to_owned(),
        };
        let mut second = first.clone();
        second.contract_version = "2".to_owned();
        let event = || EncryptedAuditEvent {
            event_id: Uuid::new_v4(),
            tenant_id: tenant.clone(),
            key_id: "key-1".to_owned(),
            nonce: [1; 24],
            ciphertext: vec![2; 128],
        };
        assert!(
            journal
                .review_contract_pin(&tenant, &tool, None, &first, "reviewer", &event())
                .unwrap()
        );
        assert!(
            !journal
                .review_contract_pin(&tenant, &tool, None, &second, "reviewer", &event())
                .unwrap()
        );
        assert_eq!(
            journal.contract_pin(&tenant, &tool).unwrap(),
            Some(first.clone())
        );
        assert_eq!(journal.contract_pin(&other, &tool).unwrap(), None);
        assert!(
            journal
                .review_contract_pin(&tenant, &tool, Some(&first), &second, "reviewer", &event())
                .unwrap()
        );
        drop(journal);
        let reopened = SqliteJournal::open(&path, "key-1").unwrap();
        assert_eq!(reopened.contract_pin(&tenant, &tool).unwrap(), Some(second));
        let connection = Connection::open(&path).unwrap();
        let (reviews, events): (i64, i64) = connection
            .query_row(
                "SELECT (SELECT COUNT(*) FROM contract_reviews),
                        (SELECT COUNT(*) FROM audit_spool)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((reviews, events), (2, 2));
    }

    #[test]
    fn full_audit_spool_rolls_back_contract_review() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let journal = SqliteJournal::open(&path, "key-1").unwrap();
        let tenant = TenantId("tenant".to_owned());
        let tool = ToolId("server/tool".to_owned());
        let contract = crate::contract::ToolContract::from_json(
            br#"{"id":"server/tool","name":"tool","source_type":"MCP","source_id":"server","contract_version":"1","owner":"host","input_schema":true}"#,
        )
        .unwrap();
        let pin = ContractPin {
            hashes: crate::fingerprint::compute_contract_hashes(&contract).unwrap(),
            contract_version: "1".to_owned(),
        };
        let connection = Connection::open(&path).unwrap();
        connection
            .execute(
                "INSERT INTO audit_spool(
                   event_id, tenant_id, key_id, nonce, ciphertext, encrypted_bytes
                 ) VALUES ('filler', 'tenant', 'key-1', zeroblob(24), zeroblob(1), ?1)",
                [16 * 1024 * 1024_i64],
            )
            .unwrap();
        let audit = EncryptedAuditEvent {
            event_id: Uuid::new_v4(),
            tenant_id: tenant.clone(),
            key_id: "key-1".to_owned(),
            nonce: [1; 24],
            ciphertext: vec![2; 128],
        };
        assert!(
            journal
                .review_contract_pin(&tenant, &tool, None, &pin, "reviewer", &audit)
                .is_err()
        );
        assert_eq!(journal.contract_pin(&tenant, &tool).unwrap(), None);
        let reviews: i64 = connection
            .query_row("SELECT COUNT(*) FROM contract_reviews", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(reviews, 0);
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
