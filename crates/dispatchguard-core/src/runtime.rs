use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{RwLock, RwLockReadGuard};

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use thiserror::Error;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::audit::AuditEvent;
use crate::fingerprint::ContractHashes;
use crate::journal::sqlite::{DispatchRecord, JournalError, SqliteJournal};
use crate::policy::{
    InvocationContext, PolicyDecision, RegistrationError, ToolRegistration, ToolRegistry,
    evaluate_policy,
};
use crate::schema::{MAX_ARGUMENT_BYTES, MAX_JSON_DEPTH};
use crate::state::{
    Effect, ExecutionState, FailureSemantics, InvocationId, ResolutionOutcome, RetryDecision,
    TenantId, ToolId,
};
use crate::strict_json::parse_bounded_json;

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("invalid tool contract")]
    InvalidContract,
    #[error("tool already registered")]
    DuplicateTool,
    #[error("invalid or unknown tool invocation")]
    InvalidInvocation,
    #[error("dispatch denied")]
    Denied,
    #[error("unresolved prior action")]
    UnresolvedPriorAction,
    #[error("journal unavailable before dispatch")]
    JournalBeforeDispatch,
    #[error("unknown outcome after dispatch")]
    UnknownAfterDispatch,
    #[error("invalid dispatch permit")]
    InvalidPermit,
    #[error("invalid HMAC key")]
    InvalidKey,
    #[error("runtime unavailable")]
    Unavailable,
    #[error("native panic contained before dispatch")]
    PanicBeforeDispatch,
}

pub struct DispatchPermit {
    invocation_id: InvocationId,
    runtime_id: Uuid,
    tool_id: ToolId,
    tenant_id: TenantId,
    principal_id: String,
    agent_id: String,
    arguments_hmac: Vec<u8>,
    hmac_key_id: String,
    effectful: bool,
    failure_unknown: bool,
    consumed: AtomicBool,
    finalized: AtomicBool,
}

impl DispatchPermit {
    #[must_use]
    pub fn invocation_id(&self) -> &InvocationId {
        &self.invocation_id
    }

    #[must_use]
    pub fn audit_event(&self, state: ExecutionState, retry: Option<RetryDecision>) -> AuditEvent {
        AuditEvent {
            event_id: Uuid::new_v4(),
            invocation_id: self.invocation_id.clone(),
            tool_id: self.tool_id.clone(),
            tenant_id: self.tenant_id.clone(),
            principal_id: self.principal_id.clone(),
            agent_id: self.agent_id.clone(),
            state,
            retry_decision: retry,
            unknown: state.is_unknown(),
            arguments_hmac: self.arguments_hmac.clone(),
            hmac_key_id: self.hmac_key_id.clone(),
            timestamp: std::time::SystemTime::now(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExecutionResult {
    pub invocation_id: InvocationId,
    pub state: ExecutionState,
    pub retry_decision: RetryDecision,
    pub unknown: bool,
    pub audit_event: AuditEvent,
    pub unresolved_record_id: Option<i64>,
    pub reason_code: Option<&'static str>,
}

pub struct Runtime {
    runtime_id: Uuid,
    registry: RwLock<ToolRegistry>,
    journal: SqliteJournal,
    key: Zeroizing<Vec<u8>>,
    key_id: String,
    allowed_resolvers: HashSet<String>,
    journal_broken: AtomicBool,
}

impl Runtime {
    #[must_use]
    pub fn new_invocation_id() -> InvocationId {
        InvocationId(Uuid::new_v4().to_string())
    }

    pub fn open(
        path: &Path,
        key_id: String,
        key: Vec<u8>,
        allowed_resolvers: HashSet<String>,
    ) -> Result<Self, RuntimeError> {
        let key = Zeroizing::new(key);
        if key.len() < 32 || key_id.is_empty() {
            return Err(RuntimeError::InvalidKey);
        }
        let journal = SqliteJournal::open(path, &key_id).map_err(|_| RuntimeError::Unavailable)?;
        journal
            .verify_or_store_key(&key)
            .map_err(|_| RuntimeError::Unavailable)?;
        journal.recover().map_err(|_| RuntimeError::Unavailable)?;
        Ok(Self {
            runtime_id: Uuid::new_v4(),
            registry: RwLock::new(ToolRegistry::default()),
            journal,
            key,
            key_id,
            allowed_resolvers,
            journal_broken: AtomicBool::new(false),
        })
    }

    pub fn open_from_key_file(
        path: &Path,
        key_id: String,
        key_path: &Path,
        allowed_resolvers: HashSet<String>,
    ) -> Result<Self, RuntimeError> {
        let key = std::fs::read(key_path).map_err(|_| RuntimeError::InvalidKey)?;
        Self::open(path, key_id, key, allowed_resolvers)
    }

    pub fn register(&self, tool: ToolRegistration) -> Result<ContractHashes, RuntimeError> {
        self.registry
            .write()
            .map_err(|_| RuntimeError::Unavailable)?
            .register(tool)
            .map_err(|error| match error {
                RegistrationError::InvalidRegistration => RuntimeError::InvalidContract,
                RegistrationError::DuplicateTool => RuntimeError::DuplicateTool,
            })
    }

    fn registry(&self) -> Result<RwLockReadGuard<'_, ToolRegistry>, RuntimeError> {
        self.registry.read().map_err(|_| RuntimeError::Unavailable)
    }

    fn hmac(&self, data: &[u8]) -> Result<Vec<u8>, RuntimeError> {
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.key).map_err(|_| RuntimeError::InvalidKey)?;
        mac.update(data);
        Ok(mac.finalize().into_bytes().to_vec())
    }

    pub fn validate_for_tool(
        &self,
        tool_id: &ToolId,
        arguments: &[u8],
    ) -> Result<(), RuntimeError> {
        let parsed = parse_bounded_json(arguments, MAX_ARGUMENT_BYTES, MAX_JSON_DEPTH)
            .map_err(|_| RuntimeError::InvalidInvocation)?;
        let registry = self.registry()?;
        let tool = registry
            .get(tool_id)
            .ok_or(RuntimeError::InvalidInvocation)?;
        if tool.input_validator.is_valid(&parsed) {
            Ok(())
        } else {
            Err(RuntimeError::InvalidInvocation)
        }
    }

    pub fn reject_invalid(
        &self,
        tool_id: &ToolId,
        arguments: Option<&[u8]>,
        context: &InvocationContext,
    ) -> Result<ExecutionResult, RuntimeError> {
        let state = ExecutionState::Created
            .transition(ExecutionState::RejectedInvalid)
            .map_err(|_| RuntimeError::Unavailable)?;
        let invocation_id = Self::new_invocation_id();
        let arguments_hmac = match arguments {
            Some(bytes) => self.hmac(bytes)?,
            None => Vec::new(),
        };
        let retry = RetryDecision::DenyRetry;
        let event = AuditEvent {
            event_id: Uuid::new_v4(),
            invocation_id: invocation_id.clone(),
            tool_id: tool_id.clone(),
            tenant_id: context.tenant_id.clone(),
            principal_id: context.principal_id.clone(),
            agent_id: context.agent_id.clone(),
            state,
            retry_decision: Some(retry),
            unknown: false,
            arguments_hmac,
            hmac_key_id: self.key_id.clone(),
            timestamp: std::time::SystemTime::now(),
        };
        Ok(ExecutionResult {
            invocation_id,
            state,
            retry_decision: retry,
            unknown: false,
            audit_event: event,
            unresolved_record_id: None,
            reason_code: Some("INVALID_INVOCATION"),
        })
    }

    /// Perform all core checks and durable persistence before allowing an adapter to start.
    pub fn begin(
        &self,
        tool_id: &ToolId,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
    ) -> Result<DispatchPermit, RuntimeError> {
        self.begin_with_id(
            Self::new_invocation_id(),
            tool_id,
            arguments,
            scope_key,
            context,
        )
    }

    pub fn begin_with_id(
        &self,
        invocation_id: InvocationId,
        tool_id: &ToolId,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
    ) -> Result<DispatchPermit, RuntimeError> {
        if self.journal_broken.load(Ordering::Acquire) {
            return Err(RuntimeError::JournalBeforeDispatch);
        }
        if scope_key.is_empty() {
            return Err(RuntimeError::InvalidInvocation);
        }
        match self.validate_for_tool(tool_id, arguments) {
            Ok(()) => {}
            Err(RuntimeError::InvalidInvocation) => return Err(RuntimeError::InvalidInvocation),
            Err(_) => return Err(RuntimeError::Denied),
        }
        let tool = self
            .registry()
            .map_err(|_| RuntimeError::Denied)?
            .get(tool_id)
            .cloned()
            .ok_or(RuntimeError::InvalidInvocation)?;
        if evaluate_policy(Some(&tool), context) != PolicyDecision::Allow {
            return Err(RuntimeError::Denied);
        }
        let scope_hmac = self.hmac(scope_key.as_bytes())?;
        let arguments_hmac = self.hmac(arguments)?;
        let record = DispatchRecord {
            invocation_id: &invocation_id,
            tenant_id: &context.tenant_id,
            tool_id,
            scope_hmac: &scope_hmac,
            arguments_hmac: &arguments_hmac,
            hmac_key_id: &self.key_id,
            effectful: Effect::from(tool.contract.effect()).is_effectful(),
            failure_unknown: FailureSemantics::from(tool.contract.failure_semantics())
                == FailureSemantics::Unknown,
        };
        self.journal
            .record_dispatching(&record)
            .map_err(|error| match error {
                JournalError::GuardBlocked => RuntimeError::UnresolvedPriorAction,
                JournalError::Unavailable | JournalError::Storage(_) => {
                    RuntimeError::JournalBeforeDispatch
                }
            })?;
        Ok(DispatchPermit {
            invocation_id,
            runtime_id: self.runtime_id,
            tool_id: tool_id.clone(),
            tenant_id: context.tenant_id.clone(),
            principal_id: context.principal_id.clone(),
            agent_id: context.agent_id.clone(),
            arguments_hmac,
            hmac_key_id: self.key_id.clone(),
            effectful: Effect::from(tool.contract.effect()).is_effectful(),
            failure_unknown: FailureSemantics::from(tool.contract.failure_semantics())
                == FailureSemantics::Unknown,
            consumed: AtomicBool::new(false),
            finalized: AtomicBool::new(false),
        })
    }

    /// Classify a caught panic using durable evidence; uncertainty fails closed.
    pub fn classify_begin_panic(&self, invocation_id: &InvocationId) -> RuntimeError {
        match self.journal.has_invocation(invocation_id) {
            Ok(false) => RuntimeError::PanicBeforeDispatch,
            Ok(true) | Err(_) => {
                self.journal_broken.store(true, Ordering::Release);
                RuntimeError::UnknownAfterDispatch
            }
        }
    }

    pub fn classify_after_dispatch_panic(&self) -> RuntimeError {
        self.journal_broken.store(true, Ordering::Release);
        RuntimeError::UnknownAfterDispatch
    }

    /// Consume the permit immediately before invoking the target.
    pub fn consume_permit(&self, permit: &DispatchPermit) -> Result<(), RuntimeError> {
        if permit.runtime_id != self.runtime_id || permit.consumed.swap(true, Ordering::AcqRel) {
            return Err(RuntimeError::InvalidPermit);
        }
        Ok(())
    }

    pub fn finalize(
        &self,
        permit: &DispatchPermit,
        state: ExecutionState,
    ) -> Result<ExecutionResult, RuntimeError> {
        if permit.runtime_id != self.runtime_id || !permit.consumed.load(Ordering::Acquire) {
            return Err(RuntimeError::InvalidPermit);
        }
        ExecutionState::Dispatching
            .transition(state)
            .map_err(|_| RuntimeError::InvalidInvocation)?;
        if permit.finalized.swap(true, Ordering::AcqRel) {
            return Err(RuntimeError::InvalidPermit);
        }
        let unknown = state.is_unknown();
        let needs_guard = permit.effectful
            && (unknown || (state == ExecutionState::FailedReported && permit.failure_unknown));
        let retry = if needs_guard || permit.effectful {
            RetryDecision::DenyRetry
        } else {
            RetryDecision::RequiresReconciliation
        };
        if self
            .journal
            .finalize(&permit.invocation_id, state, retry, needs_guard)
            .is_err()
        {
            self.journal_broken.store(true, Ordering::Release);
            return Ok(ExecutionResult {
                invocation_id: permit.invocation_id.clone(),
                state: ExecutionState::UnknownAfterDispatch,
                retry_decision: RetryDecision::DenyRetry,
                unknown: true,
                audit_event: permit.audit_event(
                    ExecutionState::UnknownAfterDispatch,
                    Some(RetryDecision::DenyRetry),
                ),
                unresolved_record_id: None,
                reason_code: None,
            });
        }
        let unresolved_record_id = if needs_guard {
            match self.journal.unresolved_record_id(&permit.invocation_id) {
                Ok(id) => id,
                Err(_) => {
                    self.journal_broken.store(true, Ordering::Release);
                    None
                }
            }
        } else {
            None
        };
        Ok(ExecutionResult {
            invocation_id: permit.invocation_id.clone(),
            state,
            retry_decision: retry,
            unknown,
            audit_event: permit.audit_event(state, Some(retry)),
            unresolved_record_id,
            reason_code: None,
        })
    }

    /// The host supplies actor identity; the core checks its trusted allowlist and tenant.
    pub fn resolve(
        &self,
        record_id: i64,
        outcome: ResolutionOutcome,
        actor: &InvocationContext,
    ) -> Result<(), RuntimeError> {
        if !self.allowed_resolvers.contains(&actor.principal_id)
            || actor.tenant_id.0.is_empty()
            || self.journal_broken.load(Ordering::Acquire)
        {
            return Err(RuntimeError::Denied);
        }
        let changed = self
            .journal
            .resolve(record_id, &actor.tenant_id, &actor.principal_id, outcome)
            .map_err(|_| RuntimeError::Unavailable)?;
        if changed {
            Ok(())
        } else {
            Err(RuntimeError::Denied)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use rusqlite::Connection;

    use super::*;
    use crate::policy::ToolRegistration;
    use crate::state::TenantId;

    fn context(principal: &str, tenant: &str) -> InvocationContext {
        InvocationContext {
            principal_id: principal.to_owned(),
            agent_id: "agent".to_owned(),
            tenant_id: TenantId(tenant.to_owned()),
        }
    }

    fn open_runtime(path: &Path) -> Runtime {
        let runtime = Runtime::open(
            path,
            "key-1".to_owned(),
            vec![7; 32],
            HashSet::from(["ops".to_owned()]),
        )
        .unwrap();
        runtime
            .register(ToolRegistration {
                contract: crate::contract::ToolContract::from_json(br#"{"id":"refund","name":"Refund","source_type":"PYTHON_CALLABLE","source_id":"refund","contract_version":"1","owner":"host","input_schema":true}"#).unwrap(),
                allowed_principals: HashSet::from(["alice".to_owned()]),
            })
            .unwrap();
        runtime
    }

    #[test]
    fn denied_and_invalid_calls_never_reach_dispatching() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let tool = ToolId("refund".to_owned());
        assert!(matches!(
            runtime.begin(
                &tool,
                br#"{"amount":1}"#,
                "invoice-1",
                &context("bob", "t1")
            ),
            Err(RuntimeError::Denied)
        ));
        assert!(matches!(
            runtime.begin(
                &tool,
                br#"{"amount":1,"amount":2}"#,
                "invoice-1",
                &context("alice", "t1")
            ),
            Err(RuntimeError::InvalidInvocation)
        ));
        let connection = Connection::open(path).unwrap();
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn schema_invalid_result_has_no_permit_or_dispatch_row() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let tool = ToolId("bounded".to_owned());
        runtime.register(ToolRegistration {
            contract: crate::contract::ToolContract::from_json(br#"{"id":"bounded","name":"Bounded","source_type":"PYTHON_CALLABLE","source_id":"bounded","contract_version":"1","owner":"host","input_schema":{"type":"object","required":["amount"],"properties":{"amount":{"type":"integer","minimum":1}}}}"#).unwrap(),
            allowed_principals: HashSet::from(["alice".to_owned()]),
        }).unwrap();
        let alice = context("alice", "t1");
        let invalid = br#"{"amount":0}"#;
        assert!(matches!(
            runtime.validate_for_tool(&tool, invalid),
            Err(RuntimeError::InvalidInvocation)
        ));
        assert!(matches!(
            runtime.begin(&tool, invalid, "scope", &alice),
            Err(RuntimeError::InvalidInvocation)
        ));
        let result = runtime
            .reject_invalid(&tool, Some(invalid), &alice)
            .unwrap();
        assert_eq!(result.state, ExecutionState::RejectedInvalid);
        assert_eq!(result.reason_code, Some("INVALID_INVOCATION"));
        assert!(!result.unknown);
        let connection = Connection::open(path).unwrap();
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn unavailable_policy_registry_denies_before_dispatch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let _ = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _guard = runtime.registry.write().unwrap();
                    panic!("poison policy registry in test");
                })
                .join()
        });
        let result = runtime.begin(
            &ToolId("refund".to_owned()),
            br#"{"value":1}"#,
            "scope",
            &context("alice", "tenant"),
        );
        assert!(matches!(result, Err(RuntimeError::Denied)));
        let connection = Connection::open(path).unwrap();
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn unknown_blocks_reworded_call_until_authenticated_resolution() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let tool = ToolId("refund".to_owned());
        let alice = context("alice", "t1");
        let permit = runtime
            .begin(&tool, br#"{"amount":1}"#, "invoice-1", &alice)
            .unwrap();
        runtime.consume_permit(&permit).unwrap();
        assert!(matches!(
            runtime.consume_permit(&permit),
            Err(RuntimeError::InvalidPermit)
        ));
        let result = runtime
            .finalize(&permit, ExecutionState::UnknownAfterDispatch)
            .unwrap();
        assert!(result.unknown);
        assert_eq!(result.retry_decision, RetryDecision::DenyRetry);
        assert!(matches!(
            runtime.begin(&tool, br#"{"amount":2}"#, "invoice-1", &alice),
            Err(RuntimeError::UnresolvedPriorAction)
        ));
        let connection = Connection::open(&path).unwrap();
        let record_id: i64 = connection
            .query_row("SELECT id FROM unresolved_actions LIMIT 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(matches!(
            runtime.resolve(record_id, ResolutionOutcome::Applied, &context("bob", "t1")),
            Err(RuntimeError::Denied)
        ));
        assert!(matches!(
            runtime.resolve(record_id, ResolutionOutcome::Applied, &context("ops", "t2")),
            Err(RuntimeError::Denied)
        ));
        runtime
            .resolve(record_id, ResolutionOutcome::Applied, &context("ops", "t1"))
            .unwrap();
        assert!(
            runtime
                .begin(&tool, br#"{"amount":2}"#, "invoice-1", &alice)
                .is_ok()
        );
    }

    #[test]
    fn wrong_key_fails_closed_on_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        drop(runtime);
        assert!(Runtime::open(&path, "key-1".to_owned(), vec![8; 32], HashSet::new()).is_err());
    }

    #[test]
    fn journal_lock_issues_no_permit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let locker = Connection::open(&path).unwrap();
        locker.execute_batch("BEGIN IMMEDIATE").unwrap();
        let result = runtime.begin(
            &ToolId("refund".to_owned()),
            br#"{"amount":1}"#,
            "invoice-1",
            &context("alice", "t1"),
        );
        assert!(matches!(result, Err(RuntimeError::JournalBeforeDispatch)));
        locker.execute_batch("ROLLBACK").unwrap();
        let count: i64 = locker
            .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn permit_cannot_cross_runtime_or_finalize_before_consumption() {
        let dir = tempfile::tempdir().unwrap();
        let path_a = dir.path().join("a.sqlite");
        let path_b = dir.path().join("b.sqlite");
        let runtime_a = open_runtime(&path_a);
        let runtime_b = open_runtime(&path_b);
        let permit = runtime_a
            .begin(
                &ToolId("refund".to_owned()),
                br#"{"amount":1}"#,
                "invoice-1",
                &context("alice", "t1"),
            )
            .unwrap();
        assert!(matches!(
            runtime_a.finalize(&permit, ExecutionState::Succeeded),
            Err(RuntimeError::InvalidPermit)
        ));
        assert!(matches!(
            runtime_b.consume_permit(&permit),
            Err(RuntimeError::InvalidPermit)
        ));
        runtime_a.consume_permit(&permit).unwrap();
        let result = runtime_a
            .finalize(&permit, ExecutionState::Succeeded)
            .unwrap();
        assert_eq!(result.state, ExecutionState::Succeeded);
        assert!(matches!(
            runtime_a.finalize(&permit, ExecutionState::Succeeded),
            Err(RuntimeError::InvalidPermit)
        ));
    }

    #[test]
    fn reported_failure_with_unknown_effect_blocks_only_its_tenant() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let tool = ToolId("refund".to_owned());
        let permit = runtime
            .begin(
                &tool,
                br#"{"amount":1}"#,
                "invoice-1",
                &context("alice", "t1"),
            )
            .unwrap();
        runtime.consume_permit(&permit).unwrap();
        let result = runtime
            .finalize(&permit, ExecutionState::FailedReported)
            .unwrap();
        assert_eq!(result.state, ExecutionState::FailedReported);
        assert_eq!(result.retry_decision, RetryDecision::DenyRetry);
        assert!(matches!(
            runtime.begin(
                &tool,
                br#"{"amount":2}"#,
                "invoice-1",
                &context("alice", "t1")
            ),
            Err(RuntimeError::UnresolvedPriorAction)
        ));
        assert!(
            runtime
                .begin(
                    &tool,
                    br#"{"amount":2}"#,
                    "invoice-1",
                    &context("alice", "t2")
                )
                .is_ok()
        );
    }
}
