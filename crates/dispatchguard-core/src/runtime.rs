use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use thiserror::Error;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::approval::{ApprovalClaims, ApprovalSigner};
use crate::audit::{AuditCipher, AuditDelivery, AuditEvent, AuditHealth};
use crate::contract::{IdempotencyGuarantee, IdempotencyMode, SourceType};
use crate::drift::{DriftDiff, DriftPolicies, compare as compare_drift};
use crate::fingerprint::ContractHashes;
use crate::idempotency::IdempotencyBinding;
use crate::journal::sqlite::{
    ContractPin, DispatchRecord, JournalError, RetryableJournalState, SqliteJournal,
};
use crate::policy::{
    InvocationContext, PolicyDecision, RegisteredTool, RegistrationError, ToolRegistration,
    ToolRegistry, evaluate_policy,
};
use crate::retry::{McpEvidence, classify_mcp};
use crate::schema::{MAX_ARGUMENT_BYTES, MAX_JSON_DEPTH};
use crate::state::{
    Effect, ExecutionState, FailureSemantics, InvocationId, OutcomeCertainty, ResolutionOutcome,
    ResultError, RetryDecision, TenantId, ToolId,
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
    #[error("callable admission overloaded")]
    Overloaded,
    #[error("idempotency key conflicts with prior arguments")]
    IdempotencyConflict,
}

const DEFAULT_GLOBAL_ACTIVE: usize = 16;
const DEFAULT_PER_TOOL_ACTIVE: usize = 4;

#[derive(Debug)]
struct AdmissionState {
    global_active: usize,
    by_tool: HashMap<ToolId, usize>,
    global_limit: usize,
    per_tool_limit: usize,
}

#[derive(Debug)]
struct LeaseInner {
    state: Arc<Mutex<AdmissionState>>,
    runtime_id: Uuid,
    invocation_id: InvocationId,
    tool_id: ToolId,
    used: AtomicBool,
}

impl Drop for LeaseInner {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.lock() {
            state.global_active = state.global_active.saturating_sub(1);
            if let Some(active) = state.by_tool.get_mut(&self.tool_id) {
                *active = active.saturating_sub(1);
                if *active == 0 {
                    state.by_tool.remove(&self.tool_id);
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct AdmissionLease {
    inner: Arc<LeaseInner>,
}

impl AdmissionLease {
    #[must_use]
    pub fn invocation_id(&self) -> &InvocationId {
        &self.inner.invocation_id
    }
}

pub struct DispatchPermit {
    invocation_id: InvocationId,
    runtime_id: Uuid,
    tool_id: ToolId,
    tenant_id: TenantId,
    principal_id: String,
    agent_id: String,
    arguments_hmac: Vec<u8>,
    scope_hmac: Vec<u8>,
    idempotency: Option<IdempotencyBinding>,
    attempt_number: u32,
    prior_unknown: bool,
    first_dispatch: Instant,
    deadline: Instant,
    retry_issued: AtomicBool,
    hmac_key_id: String,
    contract_hashes: ContractHashes,
    policy_version: String,
    protocol_version: Option<String>,
    effectful: bool,
    failure_unknown: bool,
    consumed: AtomicBool,
    finalized: AtomicBool,
    _lease: AdmissionLease,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputWithholding {
    TooLarge,
    NotJson,
    NormalizationTimeout,
}

struct FinalizationDetails {
    retry: Option<RetryDecision>,
    needs_guard: Option<bool>,
    reason_code: Option<&'static str>,
    output_withheld: bool,
    withheld_reason: Option<&'static str>,
}

impl OutputWithholding {
    #[must_use]
    pub fn as_code(self) -> &'static str {
        match self {
            Self::TooLarge => "OUTPUT_TOO_LARGE",
            Self::NotJson => "OUTPUT_NOT_JSON",
            Self::NormalizationTimeout => "OUTPUT_NORMALIZATION_TIMEOUT",
        }
    }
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
            reason_code: None,
            output_withheld: false,
            withheld_reason: None,
            unknown: state.is_unknown(),
            arguments_hmac: self.arguments_hmac.clone(),
            hmac_key_id: self.hmac_key_id.clone(),
            timestamp: std::time::SystemTime::now(),
            contract_hashes: Some(self.contract_hashes),
            policy_version: Some(self.policy_version.clone()),
            evidence: None,
            duration_ms: None,
            protocol_version: self.protocol_version.clone(),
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
    pub approval_request: Option<ApprovalRequest>,
    pub output_withheld: bool,
    pub withheld_reason: Option<&'static str>,
    pub effect_uncertain: bool,
    pub do_not_retry: bool,
    pub model_message: Option<&'static str>,
    pub outcome_certainty: Option<OutcomeCertainty>,
    pub evidence: Option<&'static str>,
    pub error: Option<ResultError>,
    pub audit_event_id: Uuid,
}

/// Read-only, test-build measurement. No permit or dispatch can result from it.
#[cfg(feature = "benchmark-probe")]
#[derive(Debug, Clone, Copy)]
pub struct LocalCheckTimings {
    pub validation_ns: u64,
    pub drift_ns: u64,
    pub guard_ns: u64,
    pub policy_ns: u64,
    pub combined_ns: u64,
}

/// Model-facing fields of an already registered contract; grants no dispatch authority.
#[derive(Debug, Clone, PartialEq)]
pub struct RegisteredToolDefinition {
    pub tool_id: ToolId,
    pub name: String,
    pub description: Option<String>,
    pub input_schema: serde_json::Value,
}

fn model_metadata(
    state: ExecutionState,
    effectful: bool,
    failure_unknown: bool,
    retry: RetryDecision,
    reason_code: Option<&str>,
) -> (bool, bool, Option<&'static str>) {
    const ESCALATE: &str = "This action may have occurred. Do not try it again. Ask a human operator to verify and resolve it.";
    let effect_uncertain = effectful
        && (state.is_unknown() || (state == ExecutionState::FailedReported && failure_unknown));
    let model_message =
        if state.is_unknown() || effect_uncertain || reason_code == Some("UNRESOLVED_PRIOR_ACTION")
        {
            Some(ESCALATE)
        } else {
            match state {
                ExecutionState::AwaitingApproval => Some("This action requires host approval."),
                ExecutionState::Succeeded => None,
                ExecutionState::FailedReported => Some("The action reported a failure."),
                ExecutionState::Created
                | ExecutionState::Validated
                | ExecutionState::RejectedInvalid
                | ExecutionState::Denied
                | ExecutionState::ApprovalExpired
                | ExecutionState::Dispatching
                | ExecutionState::FailedPreDispatch
                | ExecutionState::UnknownAfterDispatch
                | ExecutionState::CancelledPreDispatch
                | ExecutionState::CancelledAfterDispatch
                | ExecutionState::ResolvedApplied
                | ExecutionState::ResolvedNotApplied
                | ExecutionState::ResolvedAbandoned => Some("This action did not complete."),
            }
        };
    (
        effect_uncertain,
        retry == RetryDecision::DenyRetry,
        model_message,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    pub invocation_id: InvocationId,
    pub tool_id: ToolId,
    pub principal_id: String,
    pub agent_id: String,
    pub tenant_id: TenantId,
    pub arguments_hash: String,
    pub hashes: ContractHashes,
    pub policy_version: String,
    pub expires_at: u64,
}

#[derive(Debug, Clone)]
struct PendingApproval {
    request: ApprovalRequest,
    scope_hmac: Vec<u8>,
    nonce: String,
}

pub enum BeginOutcome {
    Permit(Box<DispatchPermit>),
    Result(Box<ExecutionResult>),
}

pub struct Preflight {
    runtime_id: Uuid,
    invocation_id: InvocationId,
    tool_id: ToolId,
    arguments_hmac: Vec<u8>,
    scope_hmac: Vec<u8>,
    context: InvocationContext,
    token_hmac: Option<Vec<u8>>,
    consumed: AtomicBool,
}

impl Preflight {
    #[must_use]
    pub fn invocation_id(&self) -> &InvocationId {
        &self.invocation_id
    }

    #[must_use]
    pub fn tool_id(&self) -> &ToolId {
        &self.tool_id
    }
}

pub enum PreflightOutcome {
    Ready(Box<Preflight>),
    Result(Box<ExecutionResult>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreDispatchStop {
    Deadline,
    Cancelled,
    Overloaded,
    CredentialUnavailable,
}

struct ResumeReady {
    pending: PendingApproval,
    tool: RegisteredTool,
    arguments_hmac: Vec<u8>,
    scope_hmac: Vec<u8>,
}

enum ResumeCheckOutcome {
    Ready(Box<ResumeReady>),
    Result(Box<ExecutionResult>),
}

pub struct Runtime {
    runtime_id: Uuid,
    registry: RwLock<ToolRegistry>,
    journal: SqliteJournal,
    key: Zeroizing<Vec<u8>>,
    key_id: String,
    allowed_resolvers: HashSet<String>,
    journal_broken: AtomicBool,
    audit_degraded: AtomicBool,
    approval_signer: ApprovalSigner,
    audit_cipher: AuditCipher,
    pending_approvals: Mutex<HashMap<InvocationId, PendingApproval>>,
    approval_ttl_secs: u64,
    mcp_max_retries: u32,
    admission: Arc<Mutex<AdmissionState>>,
    mcp_review_settings: RwLock<HashMap<(TenantId, ToolId), McpReviewSettings>>,
    mcp_observations: RwLock<HashMap<(TenantId, ToolId), ContractPin>>,
    mcp_protocol_versions: RwLock<HashMap<(TenantId, ToolId), String>>,
}

#[derive(Clone)]
struct McpReviewSettings {
    reviewers: HashSet<String>,
    policies: DriftPolicies,
    development_profile: bool,
}

const MAX_PENDING_APPROVALS: usize = 4_096;

fn current_unix_seconds() -> Result<u64, RuntimeError> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .map_err(|_| RuntimeError::Unavailable)
}

fn validate_policy_metadata(context: &InvocationContext) -> Result<(), RuntimeError> {
    if context
        .correlation_id
        .as_ref()
        .is_some_and(|id| id.is_empty() || id.len() > 256 || id.chars().any(char::is_control))
    {
        return Err(RuntimeError::InvalidInvocation);
    }
    let encoded =
        serde_json::to_vec(&context.metadata).map_err(|_| RuntimeError::InvalidInvocation)?;
    let parsed =
        parse_bounded_json(&encoded, 16_384, 64).map_err(|_| RuntimeError::InvalidInvocation)?;
    if !parsed.is_null() && !parsed.is_object() {
        return Err(RuntimeError::InvalidInvocation);
    }
    Ok(())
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
        let approval_signer = ApprovalSigner::new(&key).map_err(|_| RuntimeError::InvalidKey)?;
        let audit_cipher =
            AuditCipher::from_root_key(&key).map_err(|_| RuntimeError::InvalidKey)?;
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
            audit_degraded: AtomicBool::new(false),
            approval_signer,
            audit_cipher,
            pending_approvals: Mutex::new(HashMap::new()),
            approval_ttl_secs: 300,
            mcp_max_retries: 1,
            admission: Arc::new(Mutex::new(AdmissionState {
                global_active: 0,
                by_tool: HashMap::new(),
                global_limit: DEFAULT_GLOBAL_ACTIVE,
                per_tool_limit: DEFAULT_PER_TOOL_ACTIVE,
            })),
            mcp_review_settings: RwLock::new(HashMap::new()),
            mcp_observations: RwLock::new(HashMap::new()),
            mcp_protocol_versions: RwLock::new(HashMap::new()),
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

    pub fn drain_audit(
        &self,
        tenant_id: &TenantId,
        limit: usize,
    ) -> Result<Vec<AuditDelivery>, RuntimeError> {
        let events = self
            .journal
            .drain_audit(tenant_id, limit)
            .map_err(|_| RuntimeError::Unavailable)?;
        events
            .into_iter()
            .map(|event| {
                let redacted_jcs = self
                    .audit_cipher
                    .decrypt(&event)
                    .map_err(|_| RuntimeError::Unavailable)?;
                Ok(AuditDelivery {
                    event_id: event.event_id,
                    tenant_id: event.tenant_id,
                    redacted_jcs,
                })
            })
            .collect()
    }

    pub fn ack_audit(
        &self,
        tenant_id: &TenantId,
        event_ids: &[Uuid],
    ) -> Result<usize, RuntimeError> {
        self.journal
            .ack_audit(tenant_id, event_ids)
            .map_err(|_| RuntimeError::Unavailable)
    }

    pub fn audit_health(&self) -> Result<AuditHealth, RuntimeError> {
        let (pending_events, pending_encrypted_bytes) = self
            .journal
            .audit_health()
            .map_err(|_| RuntimeError::Unavailable)?;
        Ok(AuditHealth {
            pending_events,
            pending_encrypted_bytes,
            capacity_bytes: 16 * 1024 * 1024,
            delivery_degraded: self.audit_degraded.load(Ordering::Acquire),
        })
    }

    pub fn set_approval_ttl_secs(&mut self, seconds: u64) -> Result<(), RuntimeError> {
        if !(1..=900).contains(&seconds) {
            return Err(RuntimeError::InvalidContract);
        }
        self.approval_ttl_secs = seconds;
        Ok(())
    }

    pub fn set_mcp_max_retries(&mut self, retries: u32) -> Result<(), RuntimeError> {
        if retries > 3 {
            return Err(RuntimeError::InvalidContract);
        }
        self.mcp_max_retries = retries;
        Ok(())
    }

    pub fn set_admission_limits(
        &mut self,
        global_limit: usize,
        per_tool_limit: usize,
    ) -> Result<(), RuntimeError> {
        if global_limit == 0
            || per_tool_limit == 0
            || per_tool_limit > global_limit
            || global_limit > 1_024
        {
            return Err(RuntimeError::InvalidContract);
        }
        let mut state = self
            .admission
            .lock()
            .map_err(|_| RuntimeError::Unavailable)?;
        if state.global_active != 0 {
            return Err(RuntimeError::Unavailable);
        }
        state.global_limit = global_limit;
        state.per_tool_limit = per_tool_limit;
        Ok(())
    }

    pub fn acquire_lease(
        &self,
        invocation_id: &InvocationId,
        tool_id: &ToolId,
    ) -> Result<AdmissionLease, RuntimeError> {
        if self.registry()?.get(tool_id).is_none() {
            return Err(RuntimeError::InvalidInvocation);
        }
        let mut state = self
            .admission
            .lock()
            .map_err(|_| RuntimeError::Unavailable)?;
        if state.global_active >= state.global_limit
            || state.by_tool.get(tool_id).copied().unwrap_or(0) >= state.per_tool_limit
        {
            return Err(RuntimeError::Overloaded);
        }
        state.global_active += 1;
        *state.by_tool.entry(tool_id.clone()).or_insert(0) += 1;
        drop(state);
        Ok(AdmissionLease {
            inner: Arc::new(LeaseInner {
                state: Arc::clone(&self.admission),
                runtime_id: self.runtime_id,
                invocation_id: invocation_id.clone(),
                tool_id: tool_id.clone(),
                used: AtomicBool::new(false),
            }),
        })
    }

    pub fn stop_pre_dispatch(
        &self,
        preflight: Option<&Preflight>,
        tool_id: &ToolId,
        arguments: Option<&[u8]>,
        context: &InvocationContext,
        stop: PreDispatchStop,
    ) -> Result<ExecutionResult, RuntimeError> {
        let (invocation_id, arguments_hmac) = match preflight {
            Some(preflight) => {
                if preflight.runtime_id != self.runtime_id
                    || &preflight.tool_id != tool_id
                    || &preflight.context != context
                    || preflight.consumed.swap(true, Ordering::AcqRel)
                {
                    return Err(RuntimeError::InvalidPermit);
                }
                if preflight.token_hmac.is_some() {
                    self.pending_approvals
                        .lock()
                        .map_err(|_| RuntimeError::Unavailable)?
                        .remove(&preflight.invocation_id);
                }
                (
                    preflight.invocation_id.clone(),
                    preflight.arguments_hmac.clone(),
                )
            }
            None => (
                Self::new_invocation_id(),
                match arguments {
                    Some(arguments) => self.hmac(arguments)?,
                    None => Vec::new(),
                },
            ),
        };
        let (state, reason) = match stop {
            PreDispatchStop::Deadline => (ExecutionState::FailedPreDispatch, "DEADLINE_EXCEEDED"),
            PreDispatchStop::Cancelled => (
                ExecutionState::CancelledPreDispatch,
                "CANCELLED_PRE_DISPATCH",
            ),
            PreDispatchStop::Overloaded => (ExecutionState::FailedPreDispatch, "OVERLOADED"),
            PreDispatchStop::CredentialUnavailable => {
                (ExecutionState::FailedPreDispatch, "CREDENTIAL_UNAVAILABLE")
            }
        };
        self.pre_dispatch_result(
            invocation_id,
            tool_id,
            context,
            arguments_hmac,
            state,
            reason,
            None,
        )
    }

    pub fn stop_preflight(
        &self,
        preflight: &Preflight,
        stop: PreDispatchStop,
    ) -> Result<ExecutionResult, RuntimeError> {
        self.stop_pre_dispatch(
            Some(preflight),
            &preflight.tool_id,
            None,
            &preflight.context,
            stop,
        )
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

    /// Read the model-facing fields of a trusted registration without changing it.
    pub fn registered_tool_definition(
        &self,
        tool_id: &ToolId,
    ) -> Result<RegisteredToolDefinition, RuntimeError> {
        let registry = self.registry()?;
        let tool = registry
            .get(tool_id)
            .ok_or(RuntimeError::InvalidInvocation)?;
        Ok(RegisteredToolDefinition {
            tool_id: tool.contract.id.clone(),
            name: tool.contract.name.clone(),
            description: tool.contract.description.clone(),
            input_schema: tool.contract.input_schema.clone(),
        })
    }

    pub fn register_mcp(
        &self,
        tool: ToolRegistration,
        allowed_headers: &HashSet<(String, String)>,
    ) -> Result<ContractHashes, RuntimeError> {
        self.registry
            .write()
            .map_err(|_| RuntimeError::Unavailable)?
            .register_mcp(tool, allowed_headers)
            .map_err(|error| match error {
                RegistrationError::InvalidRegistration => RuntimeError::InvalidContract,
                RegistrationError::DuplicateTool => RuntimeError::DuplicateTool,
            })
    }

    pub fn replace_mcp(
        &self,
        tool: ToolRegistration,
        allowed_headers: &HashSet<(String, String)>,
    ) -> Result<ContractHashes, RuntimeError> {
        self.registry
            .write()
            .map_err(|_| RuntimeError::Unavailable)?
            .replace_mcp(tool, allowed_headers)
            .map_err(|error| match error {
                RegistrationError::InvalidRegistration => RuntimeError::InvalidContract,
                RegistrationError::DuplicateTool => RuntimeError::DuplicateTool,
            })
    }

    pub fn configure_mcp_review(
        &self,
        tenant_id: &TenantId,
        tool_id: &ToolId,
        reviewers: HashSet<String>,
        policies: DriftPolicies,
        development_profile: bool,
    ) -> Result<(), RuntimeError> {
        if tenant_id.0.trim().is_empty()
            || reviewers.is_empty()
            || reviewers.iter().any(|value| value.trim().is_empty())
        {
            return Err(RuntimeError::InvalidContract);
        }
        let registry = self.registry()?;
        let tool = registry.get(tool_id).ok_or(RuntimeError::InvalidContract)?;
        if tool.contract.source_type() != SourceType::Mcp {
            return Err(RuntimeError::InvalidContract);
        }
        let candidate = ContractPin {
            hashes: tool.hashes,
            contract_version: tool.contract.contract_version.clone(),
        };
        compare_drift(
            &candidate,
            &candidate,
            Effect::from(tool.contract.effect()),
            development_profile,
            policies,
        )
        .map_err(|_| RuntimeError::InvalidContract)?;
        drop(registry);
        self.mcp_review_settings
            .write()
            .map_err(|_| RuntimeError::Unavailable)?
            .insert(
                (tenant_id.clone(), tool_id.clone()),
                McpReviewSettings {
                    reviewers,
                    policies,
                    development_profile,
                },
            );
        Ok(())
    }

    pub fn observe_mcp_contract(
        &self,
        tenant_id: &TenantId,
        tool_id: &ToolId,
        observed: ContractPin,
    ) -> Result<(), RuntimeError> {
        if observed.contract_version.trim().is_empty()
            || !self
                .mcp_review_settings
                .read()
                .map_err(|_| RuntimeError::Unavailable)?
                .contains_key(&(tenant_id.clone(), tool_id.clone()))
        {
            return Err(RuntimeError::InvalidContract);
        }
        self.mcp_observations
            .write()
            .map_err(|_| RuntimeError::Unavailable)?
            .insert((tenant_id.clone(), tool_id.clone()), observed);
        Ok(())
    }

    pub fn set_mcp_protocol_version(
        &self,
        tenant_id: &TenantId,
        tool_id: &ToolId,
        version: &str,
    ) -> Result<(), RuntimeError> {
        if version.is_empty()
            || version.len() > 32
            || !version
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            || !self
                .mcp_review_settings
                .read()
                .map_err(|_| RuntimeError::Unavailable)?
                .contains_key(&(tenant_id.clone(), tool_id.clone()))
        {
            return Err(RuntimeError::InvalidContract);
        }
        self.mcp_protocol_versions
            .write()
            .map_err(|_| RuntimeError::Unavailable)?
            .insert((tenant_id.clone(), tool_id.clone()), version.to_owned());
        Ok(())
    }

    pub fn diff_mcp_contract(
        &self,
        tenant_id: &TenantId,
        tool_id: &ToolId,
    ) -> Result<Option<DriftDiff>, RuntimeError> {
        let key = (tenant_id.clone(), tool_id.clone());
        let observed = self
            .mcp_observations
            .read()
            .map_err(|_| RuntimeError::Unavailable)?
            .get(&key)
            .cloned()
            .ok_or(RuntimeError::InvalidContract)?;
        let settings = self
            .mcp_review_settings
            .read()
            .map_err(|_| RuntimeError::Unavailable)?
            .get(&key)
            .cloned()
            .ok_or(RuntimeError::InvalidContract)?;
        let Some(pinned) = self
            .journal
            .contract_pin(tenant_id, tool_id)
            .map_err(|_| RuntimeError::Unavailable)?
        else {
            return Ok(None);
        };
        let registry = self.registry()?;
        let tool = registry.get(tool_id).ok_or(RuntimeError::InvalidContract)?;
        compare_drift(
            &pinned,
            &observed,
            Effect::from(tool.contract.effect()),
            settings.development_profile,
            settings.policies,
        )
        .map(Some)
        .map_err(|_| RuntimeError::InvalidContract)
    }

    /// Reviewer identity comes from the authenticated host, never tool input.
    pub fn review_mcp_contract(
        &self,
        tenant_id: &TenantId,
        tool_id: &ToolId,
        reviewer_id: &str,
        expected: Option<&ContractPin>,
        reviewed_observation: &ContractPin,
    ) -> Result<bool, RuntimeError> {
        let key = (tenant_id.clone(), tool_id.clone());
        let settings = self
            .mcp_review_settings
            .read()
            .map_err(|_| RuntimeError::Unavailable)?
            .get(&key)
            .cloned()
            .ok_or(RuntimeError::Denied)?;
        if !settings.reviewers.contains(reviewer_id) {
            return Err(RuntimeError::Denied);
        }
        let observations = self
            .mcp_observations
            .read()
            .map_err(|_| RuntimeError::Unavailable)?;
        if observations.get(&key) != Some(reviewed_observation) {
            return Ok(false);
        }
        let event = AuditEvent {
            event_id: Uuid::new_v4(),
            invocation_id: Self::new_invocation_id(),
            tool_id: tool_id.clone(),
            tenant_id: tenant_id.clone(),
            principal_id: reviewer_id.to_owned(),
            agent_id: "trusted-host".to_owned(),
            state: ExecutionState::Validated,
            retry_decision: None,
            reason_code: Some("CONTRACT_REVIEW"),
            output_withheld: false,
            withheld_reason: None,
            unknown: false,
            arguments_hmac: Vec::new(),
            hmac_key_id: self.key_id.clone(),
            timestamp: std::time::SystemTime::now(),
            contract_hashes: Some(reviewed_observation.hashes),
            policy_version: None,
            evidence: None,
            duration_ms: None,
            protocol_version: None,
        };
        let encrypted = self
            .audit_cipher
            .encrypt(&event)
            .map_err(|_| RuntimeError::Unavailable)?;
        self.journal
            .review_contract_pin(
                tenant_id,
                tool_id,
                expected,
                reviewed_observation,
                reviewer_id,
                &encrypted,
            )
            .map_err(|_| RuntimeError::Unavailable)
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
    ) -> Result<serde_json::Value, RuntimeError> {
        let parsed = parse_bounded_json(arguments, MAX_ARGUMENT_BYTES, MAX_JSON_DEPTH)
            .map_err(|_| RuntimeError::InvalidInvocation)?;
        let registry = self.registry()?;
        let tool = registry
            .get(tool_id)
            .ok_or(RuntimeError::InvalidInvocation)?;
        if tool.input_validator.is_valid(&parsed) {
            Ok(parsed)
        } else {
            Err(RuntimeError::InvalidInvocation)
        }
    }

    /// Test-build path through the same validation and read-only checks used
    /// before dispatch. The durable journal check inside the dispatch commit
    /// remains authoritative; this probe never acquires a lease or permit.
    #[cfg(feature = "benchmark-probe")]
    pub fn benchmark_local_checks(
        &self,
        tool_id: &ToolId,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
    ) -> Result<LocalCheckTimings, RuntimeError> {
        fn nanos(start: Instant) -> u64 {
            start.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64
        }

        let combined_start = Instant::now();
        let stage = Instant::now();
        if self.journal_broken.load(Ordering::Acquire) {
            return Err(RuntimeError::JournalBeforeDispatch);
        }
        if scope_key.is_empty() {
            return Err(RuntimeError::InvalidInvocation);
        }
        validate_policy_metadata(context)?;
        let parsed = self.validate_for_tool(tool_id, arguments)?;
        let tool = self
            .registry()?
            .get(tool_id)
            .cloned()
            .ok_or(RuntimeError::InvalidInvocation)?;
        let validation_ns = nanos(stage);

        let stage = Instant::now();
        if tool.contract.source_type() == SourceType::Mcp {
            let expected = ContractPin {
                hashes: tool.hashes,
                contract_version: tool.contract.contract_version.clone(),
            };
            let observation = self
                .mcp_observations
                .read()
                .map_err(|_| RuntimeError::Unavailable)?;
            if observation
                .get(&(context.tenant_id.clone(), tool_id.clone()))
                .is_some_and(|observed| observed != &expected)
            {
                return Err(RuntimeError::Denied);
            }
            drop(observation);
            let pin = self
                .journal
                .contract_pin(&context.tenant_id, tool_id)
                .map_err(|_| RuntimeError::JournalBeforeDispatch)?;
            if pin.as_ref() != Some(&expected) {
                return Err(RuntimeError::Denied);
            }
        }
        let drift_ns = nanos(stage);

        let stage = Instant::now();
        let scope_hmac = self.hmac(scope_key.as_bytes())?;
        let _arguments_hmac = self.hmac(arguments)?;
        if self
            .journal
            .has_unresolved(&context.tenant_id, tool_id, &scope_hmac)
            .map_err(|_| RuntimeError::JournalBeforeDispatch)?
        {
            return Err(RuntimeError::UnresolvedPriorAction);
        }
        let guard_ns = nanos(stage);

        let stage = Instant::now();
        if !matches!(
            evaluate_policy(Some(&tool), context, &parsed),
            PolicyDecision::Allow
        ) {
            return Err(RuntimeError::Denied);
        }
        let policy_ns = nanos(stage);
        Ok(LocalCheckTimings {
            validation_ns,
            drift_ns,
            guard_ns,
            policy_ns,
            combined_ns: nanos(combined_start),
        })
    }

    pub fn contract_limits(
        &self,
        tool_id: &ToolId,
    ) -> Result<(Option<u64>, Option<u64>), RuntimeError> {
        let registry = self.registry()?;
        let tool = registry
            .get(tool_id)
            .ok_or(RuntimeError::InvalidInvocation)?;
        Ok((
            tool.contract.max_execution_time_ms,
            tool.contract.max_output_bytes,
        ))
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
            reason_code: Some("INVALID_INVOCATION"),
            output_withheld: false,
            withheld_reason: None,
            unknown: false,
            arguments_hmac,
            hmac_key_id: self.key_id.clone(),
            timestamp: std::time::SystemTime::now(),
            contract_hashes: None,
            policy_version: None,
            evidence: None,
            duration_ms: None,
            protocol_version: None,
        };
        let audit_event_id = event.event_id;
        Ok(ExecutionResult {
            invocation_id,
            state,
            retry_decision: retry,
            unknown: false,
            audit_event: event,
            unresolved_record_id: None,
            reason_code: Some("INVALID_INVOCATION"),
            approval_request: None,
            output_withheld: false,
            withheld_reason: None,
            effect_uncertain: false,
            do_not_retry: true,
            model_message: Some("This action did not complete."),
            outcome_certainty: OutcomeCertainty::for_state(state),
            evidence: None,
            error: ResultError::classify(state, Some("INVALID_INVOCATION")),
            audit_event_id,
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
        match self.prepare_with_id(invocation_id, tool_id, arguments, scope_key, context)? {
            BeginOutcome::Permit(permit) => Ok(*permit),
            BeginOutcome::Result(result) => {
                if result.state == ExecutionState::AwaitingApproval {
                    self.pending_approvals
                        .lock()
                        .map_err(|_| RuntimeError::Unavailable)?
                        .remove(&result.invocation_id);
                }
                if result.reason_code == Some("UNRESOLVED_PRIOR_ACTION") {
                    Err(RuntimeError::UnresolvedPriorAction)
                } else {
                    Err(RuntimeError::Denied)
                }
            }
        }
    }

    pub fn prepare(
        &self,
        tool_id: &ToolId,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
    ) -> Result<BeginOutcome, RuntimeError> {
        self.prepare_with_id(
            Self::new_invocation_id(),
            tool_id,
            arguments,
            scope_key,
            context,
        )
    }

    pub fn prepare_with_id(
        &self,
        invocation_id: InvocationId,
        tool_id: &ToolId,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
    ) -> Result<BeginOutcome, RuntimeError> {
        match self.preflight_with_id(invocation_id, tool_id, arguments, scope_key, context)? {
            PreflightOutcome::Ready(preflight) => {
                let lease = self.acquire_lease(preflight.invocation_id(), preflight.tool_id())?;
                self.finish_preflight(
                    &preflight,
                    &lease,
                    arguments,
                    scope_key,
                    context,
                    Duration::from_secs(30),
                )
            }
            PreflightOutcome::Result(result) => Ok(BeginOutcome::Result(result)),
        }
    }

    pub fn preflight(
        &self,
        tool_id: &ToolId,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
    ) -> Result<PreflightOutcome, RuntimeError> {
        self.preflight_with_id(
            Self::new_invocation_id(),
            tool_id,
            arguments,
            scope_key,
            context,
        )
    }

    pub fn preflight_with_id(
        &self,
        invocation_id: InvocationId,
        tool_id: &ToolId,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
    ) -> Result<PreflightOutcome, RuntimeError> {
        if self.journal_broken.load(Ordering::Acquire) {
            return Err(RuntimeError::JournalBeforeDispatch);
        }
        if scope_key.is_empty() {
            return Err(RuntimeError::InvalidInvocation);
        }
        validate_policy_metadata(context)?;
        let parsed = match self.validate_for_tool(tool_id, arguments) {
            Ok(parsed) => parsed,
            Err(RuntimeError::InvalidInvocation) => return Err(RuntimeError::InvalidInvocation),
            Err(_) => return Err(RuntimeError::Denied),
        };
        let tool = self
            .registry()
            .map_err(|_| RuntimeError::Denied)?
            .get(tool_id)
            .cloned()
            .ok_or(RuntimeError::InvalidInvocation)?;
        let scope_hmac = self.hmac(scope_key.as_bytes())?;
        let arguments_hmac = self.hmac(arguments)?;
        if self
            .journal
            .has_unresolved(&context.tenant_id, tool_id, &scope_hmac)
            .map_err(|_| RuntimeError::JournalBeforeDispatch)?
        {
            return self
                .pre_dispatch_result(
                    invocation_id,
                    tool_id,
                    context,
                    arguments_hmac,
                    ExecutionState::Denied,
                    "UNRESOLVED_PRIOR_ACTION",
                    None,
                )
                .map(|result| PreflightOutcome::Result(Box::new(result)));
        }
        match evaluate_policy(Some(&tool), context, &parsed) {
            PolicyDecision::Deny => self
                .pre_dispatch_result(
                    invocation_id,
                    tool_id,
                    context,
                    arguments_hmac,
                    ExecutionState::Denied,
                    "DENIED",
                    None,
                )
                .map(|result| PreflightOutcome::Result(Box::new(result))),
            PolicyDecision::RequireApproval => {
                let now = current_unix_seconds()?;
                let expires_at = now
                    .checked_add(self.approval_ttl_secs)
                    .ok_or(RuntimeError::Unavailable)?;
                let mut random = [0u8; 16];
                getrandom::fill(&mut random).map_err(|_| RuntimeError::Unavailable)?;
                let request = ApprovalRequest {
                    invocation_id: invocation_id.clone(),
                    tool_id: tool_id.clone(),
                    principal_id: context.principal_id.clone(),
                    agent_id: context.agent_id.clone(),
                    tenant_id: context.tenant_id.clone(),
                    arguments_hash: self
                        .approval_signer
                        .arguments_hash(&parsed)
                        .map_err(|_| RuntimeError::Unavailable)?,
                    hashes: tool.hashes,
                    policy_version: tool.policy_version,
                    expires_at,
                };
                let nonce = random.iter().map(|byte| format!("{byte:02x}")).collect();
                let mut pending = self
                    .pending_approvals
                    .lock()
                    .map_err(|_| RuntimeError::Unavailable)?;
                pending.retain(|_, value| value.request.expires_at > now);
                if pending.len() >= MAX_PENDING_APPROVALS {
                    return self
                        .pre_dispatch_result(
                            invocation_id,
                            tool_id,
                            context,
                            arguments_hmac,
                            ExecutionState::Denied,
                            "DENIED",
                            None,
                        )
                        .map(|result| PreflightOutcome::Result(Box::new(result)));
                }
                pending.insert(
                    invocation_id.clone(),
                    PendingApproval {
                        request: request.clone(),
                        scope_hmac,
                        nonce,
                    },
                );
                drop(pending);
                self.pre_dispatch_result(
                    invocation_id,
                    tool_id,
                    context,
                    arguments_hmac,
                    ExecutionState::AwaitingApproval,
                    "APPROVAL_REQUIRED",
                    Some(request),
                )
                .map(|result| PreflightOutcome::Result(Box::new(result)))
            }
            PolicyDecision::Allow => Ok(PreflightOutcome::Ready(Box::new(Preflight {
                runtime_id: self.runtime_id,
                invocation_id,
                tool_id: tool_id.clone(),
                arguments_hmac,
                scope_hmac,
                context: context.clone(),
                token_hmac: None,
                consumed: AtomicBool::new(false),
            }))),
        }
    }

    pub fn finish_preflight(
        &self,
        preflight: &Preflight,
        lease: &AdmissionLease,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
        remaining: Duration,
    ) -> Result<BeginOutcome, RuntimeError> {
        if preflight.runtime_id != self.runtime_id
            || preflight.token_hmac.is_some()
            || lease.inner.runtime_id != self.runtime_id
            || preflight.invocation_id != lease.inner.invocation_id
            || preflight.tool_id != lease.inner.tool_id
            || &preflight.context != context
            || !self
                .approval_signer
                .same_binding(&preflight.arguments_hmac, &self.hmac(arguments)?)
                .map_err(|_| RuntimeError::Unavailable)?
            || !self
                .approval_signer
                .same_binding(&preflight.scope_hmac, &self.hmac(scope_key.as_bytes())?)
                .map_err(|_| RuntimeError::Unavailable)?
        {
            return Err(RuntimeError::InvalidPermit);
        }
        if preflight.consumed.swap(true, Ordering::AcqRel) {
            return Err(RuntimeError::InvalidPermit);
        }
        if remaining.is_zero() {
            return self
                .pre_dispatch_result(
                    preflight.invocation_id.clone(),
                    &preflight.tool_id,
                    context,
                    preflight.arguments_hmac.clone(),
                    ExecutionState::FailedPreDispatch,
                    "DEADLINE_EXCEEDED",
                    None,
                )
                .map(|result| BeginOutcome::Result(Box::new(result)));
        }
        let deadline = Instant::now()
            .checked_add(remaining)
            .ok_or(RuntimeError::InvalidInvocation)?;
        let current = self.preflight_with_id(
            preflight.invocation_id.clone(),
            &preflight.tool_id,
            arguments,
            scope_key,
            context,
        )?;
        match current {
            PreflightOutcome::Ready(_) => {}
            PreflightOutcome::Result(result) => return Ok(BeginOutcome::Result(result)),
        }
        if Instant::now() >= deadline {
            return self
                .pre_dispatch_result(
                    preflight.invocation_id.clone(),
                    &preflight.tool_id,
                    context,
                    self.hmac(arguments)?,
                    ExecutionState::FailedPreDispatch,
                    "DEADLINE_EXCEEDED",
                    None,
                )
                .map(|result| BeginOutcome::Result(Box::new(result)));
        }
        if lease.inner.used.swap(true, Ordering::AcqRel) {
            return Err(RuntimeError::InvalidPermit);
        }
        let tool = self
            .registry()?
            .get(&preflight.tool_id)
            .cloned()
            .ok_or(RuntimeError::Denied)?;
        match self.dispatch(
            preflight.invocation_id.clone(),
            &preflight.tool_id,
            &tool,
            arguments,
            context,
            preflight.scope_hmac.clone(),
            preflight.arguments_hmac.clone(),
            None,
            deadline,
            lease,
        ) {
            Ok(permit) => Ok(BeginOutcome::Permit(Box::new(permit))),
            Err(RuntimeError::Denied | RuntimeError::UnresolvedPriorAction) => self
                .pre_dispatch_result(
                    preflight.invocation_id.clone(),
                    &preflight.tool_id,
                    context,
                    preflight.arguments_hmac.clone(),
                    ExecutionState::Denied,
                    "DISPATCH_DENIED",
                    None,
                )
                .map(|result| BeginOutcome::Result(Box::new(result))),
            Err(error) => Err(error),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch(
        &self,
        invocation_id: InvocationId,
        tool_id: &ToolId,
        tool: &crate::policy::RegisteredTool,
        arguments: &[u8],
        context: &InvocationContext,
        scope_hmac: Vec<u8>,
        arguments_hmac: Vec<u8>,
        nonce: Option<&str>,
        deadline: Instant,
        lease: &AdmissionLease,
    ) -> Result<DispatchPermit, RuntimeError> {
        let protocol_version = if tool.contract.source_type() == SourceType::Mcp {
            self.mcp_protocol_versions
                .read()
                .map_err(|_| RuntimeError::Unavailable)?
                .get(&(context.tenant_id.clone(), tool_id.clone()))
                .cloned()
        } else {
            None
        };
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
        let audit_event = AuditEvent {
            event_id: Uuid::new_v4(),
            invocation_id: invocation_id.clone(),
            tool_id: tool_id.clone(),
            tenant_id: context.tenant_id.clone(),
            principal_id: context.principal_id.clone(),
            agent_id: context.agent_id.clone(),
            state: ExecutionState::Dispatching,
            retry_decision: None,
            reason_code: None,
            output_withheld: false,
            withheld_reason: None,
            unknown: false,
            arguments_hmac: arguments_hmac.clone(),
            hmac_key_id: self.key_id.clone(),
            timestamp: std::time::SystemTime::now(),
            contract_hashes: Some(tool.hashes),
            policy_version: Some(tool.policy_version.clone()),
            evidence: None,
            duration_ms: None,
            protocol_version: protocol_version.clone(),
        };
        let encrypted_audit = self
            .audit_cipher
            .encrypt(&audit_event)
            .map_err(|_| RuntimeError::JournalBeforeDispatch)?;
        let idempotency = if tool.contract.source_type() == SourceType::Mcp {
            let parsed = parse_bounded_json(arguments, MAX_ARGUMENT_BYTES, MAX_JSON_DEPTH)
                .map_err(|_| RuntimeError::InvalidInvocation)?;
            Some(
                IdempotencyBinding::derive(&self.key, self.runtime_id, context, tool_id, &parsed)
                    .map_err(|_| RuntimeError::InvalidInvocation)?,
            )
        } else {
            None
        };
        let write = match tool.contract.source_type() {
            crate::contract::SourceType::Mcp => {
                let expected_pin = ContractPin {
                    hashes: tool.hashes,
                    contract_version: tool.contract.contract_version.clone(),
                };
                // A refreshed definition must be installed and reviewed before
                // any further dispatch; a stale registry entry cannot use its
                // old durable pin after discovery observes a changed contract.
                let observation = self
                    .mcp_observations
                    .read()
                    .map_err(|_| RuntimeError::Unavailable)?;
                if let Some(observed) =
                    observation.get(&(context.tenant_id.clone(), tool_id.clone()))
                    && observed != &expected_pin
                {
                    return Err(RuntimeError::Denied);
                }
                self.journal.record_mcp_dispatching_with_audit(
                    &record,
                    nonce,
                    &encrypted_audit,
                    &expected_pin,
                    idempotency.as_ref(),
                )
            }
            crate::contract::SourceType::PythonCallable => match nonce {
                Some(nonce) => self.journal.record_approved_dispatching_with_audit(
                    &record,
                    nonce,
                    &encrypted_audit,
                ),
                None => self
                    .journal
                    .record_dispatching_with_audit(&record, &encrypted_audit),
            },
        };
        write.map_err(|error| match error {
            JournalError::GuardBlocked => RuntimeError::UnresolvedPriorAction,
            JournalError::DriftBlocked => RuntimeError::Denied,
            JournalError::IdempotencyConflict => RuntimeError::IdempotencyConflict,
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
            scope_hmac,
            idempotency,
            attempt_number: 1,
            prior_unknown: false,
            first_dispatch: Instant::now(),
            deadline,
            retry_issued: AtomicBool::new(false),
            hmac_key_id: self.key_id.clone(),
            contract_hashes: tool.hashes,
            policy_version: tool.policy_version.clone(),
            protocol_version,
            effectful: Effect::from(tool.contract.effect()).is_effectful(),
            failure_unknown: FailureSemantics::from(tool.contract.failure_semantics())
                == FailureSemantics::Unknown,
            consumed: AtomicBool::new(false),
            finalized: AtomicBool::new(false),
            _lease: lease.clone(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn pre_dispatch_result(
        &self,
        invocation_id: InvocationId,
        tool_id: &ToolId,
        context: &InvocationContext,
        arguments_hmac: Vec<u8>,
        state: ExecutionState,
        reason: &'static str,
        approval_request: Option<ApprovalRequest>,
    ) -> Result<ExecutionResult, RuntimeError> {
        let validated = ExecutionState::Created
            .transition(ExecutionState::Validated)
            .map_err(|_| RuntimeError::Unavailable)?;
        if state == ExecutionState::ApprovalExpired {
            validated
                .transition(ExecutionState::AwaitingApproval)
                .and_then(|pending| pending.transition(state))
                .map_err(|_| RuntimeError::Unavailable)?;
        } else {
            validated
                .transition(state)
                .map_err(|_| RuntimeError::Unavailable)?;
        }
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
            reason_code: Some(reason),
            output_withheld: false,
            withheld_reason: None,
            unknown: false,
            arguments_hmac,
            hmac_key_id: self.key_id.clone(),
            timestamp: std::time::SystemTime::now(),
            contract_hashes: None,
            policy_version: None,
            evidence: None,
            duration_ms: None,
            protocol_version: None,
        };
        let audit_event_id = event.event_id;
        Ok(ExecutionResult {
            invocation_id,
            state,
            retry_decision: retry,
            unknown: false,
            audit_event: event,
            unresolved_record_id: None,
            reason_code: Some(reason),
            approval_request,
            output_withheld: false,
            withheld_reason: None,
            effect_uncertain: false,
            do_not_retry: true,
            model_message: model_metadata(state, false, false, retry, Some(reason)).2,
            outcome_certainty: OutcomeCertainty::for_state(state),
            evidence: None,
            error: ResultError::classify(state, Some(reason)),
            audit_event_id,
        })
    }

    pub fn issue_approval(
        &self,
        invocation_id: &InvocationId,
        approver: &InvocationContext,
    ) -> Result<String, RuntimeError> {
        let now = current_unix_seconds()?;
        let pending = self
            .pending_approvals
            .lock()
            .map_err(|_| RuntimeError::Unavailable)?
            .get(invocation_id)
            .cloned()
            .ok_or(RuntimeError::Denied)?;
        if pending.request.expires_at <= now || pending.request.tenant_id != approver.tenant_id {
            return Err(RuntimeError::Denied);
        }
        let tool = self
            .registry()?
            .get(&pending.request.tool_id)
            .cloned()
            .ok_or(RuntimeError::Denied)?;
        if !tool
            .allowed_approvers
            .get(&approver.tenant_id)
            .is_some_and(|ids| ids.contains(&approver.principal_id))
        {
            return Err(RuntimeError::Denied);
        }
        self.approval_signer
            .sign(&ApprovalClaims {
                invocation_id: pending.request.invocation_id.0,
                tool_id: pending.request.tool_id.0,
                principal_id: pending.request.principal_id,
                agent_id: pending.request.agent_id,
                tenant_id: pending.request.tenant_id.0,
                arguments_hash: pending.request.arguments_hash,
                server_structural_hash: pending.request.hashes.server_structural_hash.to_hex(),
                server_semantic_hash: pending.request.hashes.server_semantic_hash.to_hex(),
                local_contract_hash: pending.request.hashes.local_contract_hash.to_hex(),
                policy_version: pending.request.policy_version,
                approver_id: approver.principal_id.clone(),
                issued_at: now,
                expires_at: pending.request.expires_at,
                nonce: pending.nonce,
            })
            .map_err(|_| RuntimeError::Unavailable)
    }

    #[cfg(feature = "fault-injection")]
    pub fn inject_expire_pending_approval(
        &self,
        invocation_id: &InvocationId,
    ) -> Result<(), RuntimeError> {
        let mut pending = self
            .pending_approvals
            .lock()
            .map_err(|_| RuntimeError::Unavailable)?;
        let request = pending
            .get_mut(invocation_id)
            .ok_or(RuntimeError::InvalidInvocation)?;
        request.request.expires_at = 1;
        Ok(())
    }

    pub fn resume(
        &self,
        invocation_id: &InvocationId,
        token: &str,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
    ) -> Result<BeginOutcome, RuntimeError> {
        match self.preflight_resume(invocation_id, token, arguments, scope_key, context)? {
            PreflightOutcome::Ready(preflight) => {
                let lease = self.acquire_lease(preflight.invocation_id(), preflight.tool_id())?;
                self.finish_resume(
                    &preflight,
                    &lease,
                    token,
                    arguments,
                    scope_key,
                    context,
                    Duration::from_secs(30),
                )
            }
            PreflightOutcome::Result(result) => Ok(BeginOutcome::Result(result)),
        }
    }

    pub fn preflight_resume(
        &self,
        invocation_id: &InvocationId,
        token: &str,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
    ) -> Result<PreflightOutcome, RuntimeError> {
        match self.check_resume(invocation_id, token, arguments, scope_key, context)? {
            ResumeCheckOutcome::Ready(checked) => {
                Ok(PreflightOutcome::Ready(Box::new(Preflight {
                    runtime_id: self.runtime_id,
                    invocation_id: invocation_id.clone(),
                    tool_id: checked.pending.request.tool_id,
                    arguments_hmac: checked.arguments_hmac,
                    scope_hmac: checked.scope_hmac,
                    context: context.clone(),
                    token_hmac: Some(self.hmac(token.as_bytes())?),
                    consumed: AtomicBool::new(false),
                })))
            }
            ResumeCheckOutcome::Result(result) => Ok(PreflightOutcome::Result(result)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn finish_resume(
        &self,
        preflight: &Preflight,
        lease: &AdmissionLease,
        token: &str,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
        remaining: Duration,
    ) -> Result<BeginOutcome, RuntimeError> {
        let token_hmac = self.hmac(token.as_bytes())?;
        if preflight.runtime_id != self.runtime_id
            || lease.inner.runtime_id != self.runtime_id
            || preflight.invocation_id != lease.inner.invocation_id
            || preflight.tool_id != lease.inner.tool_id
            || &preflight.context != context
            || !preflight.token_hmac.as_ref().is_some_and(|expected| {
                self.approval_signer
                    .same_binding(expected, &token_hmac)
                    .unwrap_or(false)
            })
            || !self
                .approval_signer
                .same_binding(&preflight.arguments_hmac, &self.hmac(arguments)?)
                .map_err(|_| RuntimeError::Unavailable)?
            || !self
                .approval_signer
                .same_binding(&preflight.scope_hmac, &self.hmac(scope_key.as_bytes())?)
                .map_err(|_| RuntimeError::Unavailable)?
        {
            return Err(RuntimeError::InvalidPermit);
        }
        if preflight.consumed.swap(true, Ordering::AcqRel) {
            return Err(RuntimeError::InvalidPermit);
        }
        if remaining.is_zero() {
            self.pending_approvals
                .lock()
                .map_err(|_| RuntimeError::Unavailable)?
                .remove(&preflight.invocation_id);
            return self
                .pre_dispatch_result(
                    preflight.invocation_id.clone(),
                    &preflight.tool_id,
                    context,
                    preflight.arguments_hmac.clone(),
                    ExecutionState::FailedPreDispatch,
                    "DEADLINE_EXCEEDED",
                    None,
                )
                .map(|result| BeginOutcome::Result(Box::new(result)));
        }
        let deadline = Instant::now()
            .checked_add(remaining)
            .ok_or(RuntimeError::InvalidInvocation)?;
        let checked = match self.check_resume(
            &preflight.invocation_id,
            token,
            arguments,
            scope_key,
            context,
        )? {
            ResumeCheckOutcome::Ready(checked) => checked,
            ResumeCheckOutcome::Result(result) => return Ok(BeginOutcome::Result(result)),
        };
        if Instant::now() >= deadline {
            self.pending_approvals
                .lock()
                .map_err(|_| RuntimeError::Unavailable)?
                .remove(&preflight.invocation_id);
            return self
                .pre_dispatch_result(
                    preflight.invocation_id.clone(),
                    &preflight.tool_id,
                    context,
                    preflight.arguments_hmac.clone(),
                    ExecutionState::FailedPreDispatch,
                    "DEADLINE_EXCEEDED",
                    None,
                )
                .map(|result| BeginOutcome::Result(Box::new(result)));
        }
        if lease.inner.used.swap(true, Ordering::AcqRel) {
            return Err(RuntimeError::InvalidPermit);
        }
        if self
            .pending_approvals
            .lock()
            .map_err(|_| RuntimeError::Unavailable)?
            .remove(&preflight.invocation_id)
            .is_none()
        {
            return match self.invalid_approval(
                &checked.pending.request,
                context,
                checked.arguments_hmac,
            )? {
                ResumeCheckOutcome::Result(result) => Ok(BeginOutcome::Result(result)),
                ResumeCheckOutcome::Ready(_) => Err(RuntimeError::Unavailable),
            };
        }
        match self.dispatch(
            preflight.invocation_id.clone(),
            &preflight.tool_id,
            &checked.tool,
            arguments,
            context,
            checked.scope_hmac,
            checked.arguments_hmac,
            Some(&checked.pending.nonce),
            deadline,
            lease,
        ) {
            Ok(permit) => Ok(BeginOutcome::Permit(Box::new(permit))),
            Err(RuntimeError::Denied) => self
                .pre_dispatch_result(
                    preflight.invocation_id.clone(),
                    &preflight.tool_id,
                    context,
                    self.hmac(arguments)?,
                    ExecutionState::Denied,
                    "DISPATCH_DENIED",
                    None,
                )
                .map(|result| BeginOutcome::Result(Box::new(result))),
            Err(RuntimeError::UnresolvedPriorAction) => self
                .pre_dispatch_result(
                    preflight.invocation_id.clone(),
                    &preflight.tool_id,
                    context,
                    self.hmac(arguments)?,
                    ExecutionState::Denied,
                    "UNRESOLVED_PRIOR_ACTION",
                    None,
                )
                .map(|result| BeginOutcome::Result(Box::new(result))),
            Err(error) => Err(error),
        }
    }

    fn check_resume(
        &self,
        invocation_id: &InvocationId,
        token: &str,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
    ) -> Result<ResumeCheckOutcome, RuntimeError> {
        validate_policy_metadata(context)?;
        let arguments_hmac = self.hmac(arguments)?;
        let pending = self
            .pending_approvals
            .lock()
            .map_err(|_| RuntimeError::Unavailable)?
            .get(invocation_id)
            .cloned();
        let Some(pending) = pending else {
            return self
                .pre_dispatch_result(
                    invocation_id.clone(),
                    &ToolId(String::new()),
                    context,
                    arguments_hmac,
                    ExecutionState::Denied,
                    "INVALID_APPROVAL",
                    None,
                )
                .map(|result| ResumeCheckOutcome::Result(Box::new(result)));
        };
        let request = &pending.request;
        if !self
            .approval_signer
            .same_binding(
                request.principal_id.as_bytes(),
                context.principal_id.as_bytes(),
            )
            .map_err(|_| RuntimeError::Unavailable)?
            || !self
                .approval_signer
                .same_binding(request.agent_id.as_bytes(), context.agent_id.as_bytes())
                .map_err(|_| RuntimeError::Unavailable)?
            || !self
                .approval_signer
                .same_binding(
                    request.tenant_id.0.as_bytes(),
                    context.tenant_id.0.as_bytes(),
                )
                .map_err(|_| RuntimeError::Unavailable)?
        {
            return self.invalid_approval(request, context, arguments_hmac);
        }
        let now = current_unix_seconds()?;
        if request.expires_at <= now {
            self.pending_approvals
                .lock()
                .map_err(|_| RuntimeError::Unavailable)?
                .remove(invocation_id);
            return self
                .pre_dispatch_result(
                    invocation_id.clone(),
                    &request.tool_id,
                    context,
                    arguments_hmac,
                    ExecutionState::ApprovalExpired,
                    "APPROVAL_EXPIRED",
                    None,
                )
                .map(|result| ResumeCheckOutcome::Result(Box::new(result)));
        }
        let parsed = match self.validate_for_tool(&request.tool_id, arguments) {
            Ok(parsed) => parsed,
            Err(RuntimeError::InvalidInvocation) => {
                return self
                    .reject_invalid(&request.tool_id, Some(arguments), context)
                    .map(|result| ResumeCheckOutcome::Result(Box::new(result)));
            }
            Err(error) => return Err(error),
        };
        let canonical_hash = self
            .approval_signer
            .arguments_hash(&parsed)
            .map_err(|_| RuntimeError::Unavailable)?;
        let scope_hmac = self.hmac(scope_key.as_bytes())?;
        let tool = self
            .registry()?
            .get(&request.tool_id)
            .cloned()
            .ok_or(RuntimeError::Denied)?;
        let claims = self.approval_signer.verify(token, now);
        let valid_claims = claims.is_ok_and(|claims| {
            let authorized = tool
                .allowed_approvers
                .get(&request.tenant_id)
                .is_some_and(|ids| ids.contains(&claims.approver_id));
            let expected = ApprovalClaims {
                invocation_id: request.invocation_id.0.clone(),
                tool_id: request.tool_id.0.clone(),
                principal_id: request.principal_id.clone(),
                agent_id: request.agent_id.clone(),
                tenant_id: request.tenant_id.0.clone(),
                arguments_hash: request.arguments_hash.clone(),
                server_structural_hash: request.hashes.server_structural_hash.to_hex(),
                server_semantic_hash: request.hashes.server_semantic_hash.to_hex(),
                local_contract_hash: request.hashes.local_contract_hash.to_hex(),
                policy_version: request.policy_version.clone(),
                approver_id: claims.approver_id.clone(),
                issued_at: claims.issued_at,
                expires_at: request.expires_at,
                nonce: pending.nonce.clone(),
            };
            authorized
                && serde_json::to_vec(&claims)
                    .ok()
                    .zip(serde_json::to_vec(&expected).ok())
                    .and_then(|(actual, expected)| {
                        self.approval_signer.same_binding(&actual, &expected).ok()
                    })
                    .unwrap_or(false)
        });
        let current_binding_matches = self
            .approval_signer
            .same_binding(
                tool.hashes.server_structural_hash.as_bytes(),
                request.hashes.server_structural_hash.as_bytes(),
            )
            .map_err(|_| RuntimeError::Unavailable)?
            & self
                .approval_signer
                .same_binding(
                    tool.hashes.server_semantic_hash.as_bytes(),
                    request.hashes.server_semantic_hash.as_bytes(),
                )
                .map_err(|_| RuntimeError::Unavailable)?
            & self
                .approval_signer
                .same_binding(
                    tool.hashes.local_contract_hash.as_bytes(),
                    request.hashes.local_contract_hash.as_bytes(),
                )
                .map_err(|_| RuntimeError::Unavailable)?
            & self
                .approval_signer
                .same_binding(
                    tool.policy_version.as_bytes(),
                    request.policy_version.as_bytes(),
                )
                .map_err(|_| RuntimeError::Unavailable)?;
        if !current_binding_matches {
            self.pending_approvals
                .lock()
                .map_err(|_| RuntimeError::Unavailable)?
                .remove(invocation_id);
            return self.invalid_approval(request, context, arguments_hmac);
        }
        if !valid_claims
            || !self
                .approval_signer
                .same_binding(canonical_hash.as_bytes(), request.arguments_hash.as_bytes())
                .map_err(|_| RuntimeError::Unavailable)?
            || !self
                .approval_signer
                .same_binding(&scope_hmac, &pending.scope_hmac)
                .map_err(|_| RuntimeError::Unavailable)?
        {
            return self.invalid_approval(request, context, arguments_hmac);
        }
        if self
            .journal
            .has_unresolved(&context.tenant_id, &request.tool_id, &scope_hmac)
            .map_err(|_| RuntimeError::JournalBeforeDispatch)?
        {
            self.pending_approvals
                .lock()
                .map_err(|_| RuntimeError::Unavailable)?
                .remove(invocation_id);
            return self.invalid_approval(request, context, arguments_hmac);
        }
        if evaluate_policy(Some(&tool), context, &parsed) == PolicyDecision::Deny {
            self.pending_approvals
                .lock()
                .map_err(|_| RuntimeError::Unavailable)?
                .remove(invocation_id);
            return self
                .pre_dispatch_result(
                    invocation_id.clone(),
                    &request.tool_id,
                    context,
                    arguments_hmac,
                    ExecutionState::Denied,
                    "DENIED",
                    None,
                )
                .map(|result| ResumeCheckOutcome::Result(Box::new(result)));
        }
        Ok(ResumeCheckOutcome::Ready(Box::new(ResumeReady {
            pending,
            tool,
            arguments_hmac,
            scope_hmac,
        })))
    }

    fn invalid_approval(
        &self,
        request: &ApprovalRequest,
        context: &InvocationContext,
        arguments_hmac: Vec<u8>,
    ) -> Result<ResumeCheckOutcome, RuntimeError> {
        self.pre_dispatch_result(
            request.invocation_id.clone(),
            &request.tool_id,
            context,
            arguments_hmac,
            ExecutionState::Denied,
            "INVALID_APPROVAL",
            None,
        )
        .map(|result| ResumeCheckOutcome::Result(Box::new(result)))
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

    /// Return a provider delivery key only for a trusted declared MCP mode.
    /// The binding may pass it to the SDK transport; it must never log it.
    pub fn mcp_delivery_key(
        &self,
        permit: &DispatchPermit,
    ) -> Result<Option<String>, RuntimeError> {
        if permit.runtime_id != self.runtime_id {
            return Err(RuntimeError::InvalidPermit);
        }
        let registry = self.registry()?;
        let tool = registry
            .get(&permit.tool_id)
            .ok_or(RuntimeError::InvalidPermit)?;
        if tool.contract.source_type() != SourceType::Mcp || tool.hashes != permit.contract_hashes {
            return Err(RuntimeError::InvalidPermit);
        }
        if tool.contract.idempotency.mode == IdempotencyMode::None {
            return Ok(None);
        }
        let binding = permit
            .idempotency
            .as_ref()
            .ok_or(RuntimeError::InvalidPermit)?;
        Ok(Some(binding.key_hex()))
    }

    /// Authorize only a second or later attempt of this exact invocation.
    /// The previous permit's admission slot stays counted until all attempts exit.
    pub fn authorize_mcp_retry(
        &self,
        previous: &DispatchPermit,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
    ) -> Result<DispatchPermit, RuntimeError> {
        self.authorize_mcp_retry_at(previous, arguments, scope_key, context, Instant::now())
    }

    fn authorize_mcp_retry_at(
        &self,
        previous: &DispatchPermit,
        arguments: &[u8],
        scope_key: &str,
        context: &InvocationContext,
        now: Instant,
    ) -> Result<DispatchPermit, RuntimeError> {
        if previous.retry_issued.load(Ordering::Acquire) {
            return Err(RuntimeError::InvalidPermit);
        }
        if previous.runtime_id != self.runtime_id
            || !previous.consumed.load(Ordering::Acquire)
            || !previous.finalized.load(Ordering::Acquire)
            || previous.attempt_number > self.mcp_max_retries
            || now >= previous.deadline
            || previous.tenant_id != context.tenant_id
            || previous.principal_id != context.principal_id
            || previous.agent_id != context.agent_id
            || scope_key.is_empty()
            || self.journal_broken.load(Ordering::Acquire)
        {
            return Err(RuntimeError::Denied);
        }
        let tool = self
            .registry()?
            .get(&previous.tool_id)
            .cloned()
            .ok_or(RuntimeError::Denied)?;
        if tool.contract.source_type() != SourceType::Mcp
            || tool.hashes != previous.contract_hashes
            || tool.policy_version != previous.policy_version
        {
            return Err(RuntimeError::Denied);
        }
        let prior_state = self
            .journal
            .retryable_state(&previous.invocation_id)
            .map_err(|_| RuntimeError::Denied)?;
        let prior_execution_state = match prior_state {
            RetryableJournalState::FailedPreDispatch => ExecutionState::FailedPreDispatch,
            RetryableJournalState::FailedReported => ExecutionState::FailedReported,
            RetryableJournalState::UnknownAfterDispatch => ExecutionState::UnknownAfterDispatch,
        };
        prior_execution_state
            .transition(ExecutionState::Dispatching)
            .map_err(|_| RuntimeError::Denied)?;
        let require_guard = match prior_state {
            RetryableJournalState::FailedPreDispatch => {
                if !tool.contract.retry_policy.allow_proven_pre_dispatch {
                    return Err(RuntimeError::Denied);
                }
                false
            }
            RetryableJournalState::FailedReported => {
                if previous.effectful && previous.failure_unknown {
                    true
                } else if tool.contract.retry_policy.allow_atomic_reported_failure {
                    false
                } else {
                    return Err(RuntimeError::Denied);
                }
            }
            RetryableJournalState::UnknownAfterDispatch => {
                if previous.effectful {
                    true
                } else if tool.contract.retry_policy.allow_read_only_unknown {
                    false
                } else {
                    return Err(RuntimeError::Denied);
                }
            }
        };
        if require_guard {
            let window_ms = match tool.contract.idempotency.guarantee {
                IdempotencyGuarantee::ProviderEnforced => tool.contract.idempotency.window_ms,
                IdempotencyGuarantee::None => None,
            }
            .ok_or(RuntimeError::Denied)?;
            if tool.contract.idempotency.mode == IdempotencyMode::None
                || now.saturating_duration_since(previous.first_dispatch)
                    >= Duration::from_millis(window_ms)
            {
                return Err(RuntimeError::Denied);
            }
        }
        let parsed = self.validate_for_tool(&previous.tool_id, arguments)?;
        if evaluate_policy(Some(&tool), context, &parsed) != PolicyDecision::Allow {
            return Err(RuntimeError::Denied);
        }
        let scope_hmac = self.hmac(scope_key.as_bytes())?;
        if !self
            .approval_signer
            .same_binding(&previous.scope_hmac, &scope_hmac)
            .map_err(|_| RuntimeError::Unavailable)?
        {
            return Err(RuntimeError::Denied);
        }
        let idempotency = IdempotencyBinding::derive(
            &self.key,
            self.runtime_id,
            context,
            &previous.tool_id,
            &parsed,
        )
        .map_err(|_| RuntimeError::InvalidInvocation)?;
        let old = previous.idempotency.as_ref().ok_or(RuntimeError::Denied)?;
        if !self
            .approval_signer
            .same_binding(old.key_bytes(), idempotency.key_bytes())
            .map_err(|_| RuntimeError::Unavailable)?
            || !self
                .approval_signer
                .same_binding(old.arguments_hmac(), idempotency.arguments_hmac())
                .map_err(|_| RuntimeError::Unavailable)?
        {
            return Err(RuntimeError::IdempotencyConflict);
        }
        if previous.retry_issued.swap(true, Ordering::AcqRel) {
            return Err(RuntimeError::InvalidPermit);
        }
        let attempt_number = previous
            .attempt_number
            .checked_add(1)
            .ok_or(RuntimeError::Denied)?;
        let record = DispatchRecord {
            invocation_id: &previous.invocation_id,
            tenant_id: &previous.tenant_id,
            tool_id: &previous.tool_id,
            scope_hmac: &previous.scope_hmac,
            arguments_hmac: &previous.arguments_hmac,
            hmac_key_id: &self.key_id,
            effectful: previous.effectful,
            failure_unknown: previous.failure_unknown,
        };
        let audit_event = previous.audit_event(ExecutionState::Dispatching, None);
        let audit = self
            .audit_cipher
            .encrypt(&audit_event)
            .map_err(|_| RuntimeError::JournalBeforeDispatch)?;
        let expected_pin = ContractPin {
            hashes: tool.hashes,
            contract_version: tool.contract.contract_version.clone(),
        };
        self.journal
            .record_mcp_retry_dispatching(
                &record,
                &expected_pin,
                &idempotency,
                attempt_number,
                require_guard,
                &audit,
            )
            .map_err(|error| match error {
                JournalError::DriftBlocked | JournalError::GuardBlocked => RuntimeError::Denied,
                JournalError::IdempotencyConflict => RuntimeError::IdempotencyConflict,
                JournalError::Unavailable | JournalError::Storage(_) => {
                    RuntimeError::JournalBeforeDispatch
                }
            })?;
        Ok(DispatchPermit {
            invocation_id: previous.invocation_id.clone(),
            runtime_id: self.runtime_id,
            tool_id: previous.tool_id.clone(),
            tenant_id: previous.tenant_id.clone(),
            principal_id: previous.principal_id.clone(),
            agent_id: previous.agent_id.clone(),
            arguments_hmac: previous.arguments_hmac.clone(),
            scope_hmac: previous.scope_hmac.clone(),
            idempotency: Some(idempotency),
            attempt_number,
            prior_unknown: prior_state == RetryableJournalState::UnknownAfterDispatch
                || require_guard,
            first_dispatch: previous.first_dispatch,
            deadline: previous.deadline,
            retry_issued: AtomicBool::new(false),
            hmac_key_id: self.key_id.clone(),
            contract_hashes: previous.contract_hashes,
            policy_version: previous.policy_version.clone(),
            protocol_version: previous.protocol_version.clone(),
            effectful: previous.effectful,
            failure_unknown: previous.failure_unknown,
            consumed: AtomicBool::new(false),
            finalized: AtomicBool::new(false),
            _lease: previous._lease.clone(),
        })
    }

    pub fn finalize(
        &self,
        permit: &DispatchPermit,
        state: ExecutionState,
    ) -> Result<ExecutionResult, RuntimeError> {
        self.finalize_with_output(permit, state, None)
    }

    pub fn finalize_with_output(
        &self,
        permit: &DispatchPermit,
        state: ExecutionState,
        withholding: Option<OutputWithholding>,
    ) -> Result<ExecutionResult, RuntimeError> {
        let tool = self
            .registry()?
            .get(&permit.tool_id)
            .cloned()
            .ok_or(RuntimeError::InvalidPermit)?;
        if tool.contract.source_type() != SourceType::PythonCallable {
            return Err(RuntimeError::InvalidPermit);
        }
        self.finalize_with_details(
            permit,
            state,
            FinalizationDetails {
                retry: None,
                needs_guard: None,
                reason_code: None,
                output_withheld: withholding.is_some(),
                withheld_reason: withholding.map(OutputWithholding::as_code),
            },
        )
    }

    /// Classify a complete MCP attempt from a typed transport observation.
    /// Adapter exception text and credentials never cross this boundary.
    pub fn finalize_mcp(
        &self,
        permit: &DispatchPermit,
        evidence: McpEvidence,
        model_output_withheld: bool,
    ) -> Result<ExecutionResult, RuntimeError> {
        self.finalize_mcp_with_output(
            permit,
            evidence,
            model_output_withheld.then_some(OutputWithholding::TooLarge),
        )
    }

    pub fn finalize_mcp_with_output(
        &self,
        permit: &DispatchPermit,
        evidence: McpEvidence,
        model_withholding: Option<OutputWithholding>,
    ) -> Result<ExecutionResult, RuntimeError> {
        let tool = self
            .registry()?
            .get(&permit.tool_id)
            .cloned()
            .ok_or(RuntimeError::InvalidPermit)?;
        if tool.contract.source_type() != SourceType::Mcp || tool.hashes != permit.contract_hashes {
            return Err(RuntimeError::InvalidPermit);
        }
        let now = Instant::now();
        let attempts_remain =
            permit.attempt_number <= self.mcp_max_retries && now < permit.deadline;
        let provider_retry_bound = attempts_remain
            && permit.idempotency.is_some()
            && tool.contract.idempotency.mode != IdempotencyMode::None
            && tool.contract.idempotency.guarantee == IdempotencyGuarantee::ProviderEnforced
            && tool.contract.idempotency.window_ms.is_some_and(|window| {
                now.saturating_duration_since(permit.first_dispatch) < Duration::from_millis(window)
            });
        let classification = classify_mcp(
            evidence,
            Effect::from(tool.contract.effect()),
            FailureSemantics::from(tool.contract.failure_semantics()),
            tool.contract.retry_policy,
            provider_retry_bound,
        );
        let retry = if attempts_remain {
            classification.retry
        } else {
            RetryDecision::DenyRetry
        };
        let output_withheld = classification.output_withheld || model_withholding.is_some();
        if model_withholding.is_some() && classification.state != ExecutionState::Succeeded {
            return Err(RuntimeError::InvalidInvocation);
        }
        self.finalize_with_details(
            permit,
            classification.state,
            FinalizationDetails {
                retry: Some(retry),
                needs_guard: Some(classification.needs_guard),
                reason_code: Some(classification.reason_code),
                output_withheld,
                withheld_reason: if classification.output_withheld {
                    Some(classification.reason_code)
                } else if let Some(reason) = model_withholding {
                    Some(reason.as_code())
                } else {
                    None
                },
            },
        )
    }

    fn finalize_with_details(
        &self,
        permit: &DispatchPermit,
        state: ExecutionState,
        details: FinalizationDetails,
    ) -> Result<ExecutionResult, RuntimeError> {
        let state = if permit.prior_unknown && state != ExecutionState::Succeeded {
            ExecutionState::UnknownAfterDispatch
        } else {
            state
        };
        if permit.runtime_id != self.runtime_id || !permit.consumed.load(Ordering::Acquire) {
            return Err(RuntimeError::InvalidPermit);
        }
        if details.output_withheld && state != ExecutionState::Succeeded && !state.is_unknown() {
            return Err(RuntimeError::InvalidInvocation);
        }
        ExecutionState::Dispatching
            .transition(state)
            .map_err(|_| RuntimeError::InvalidInvocation)?;
        if permit.finalized.swap(true, Ordering::AcqRel) {
            return Err(RuntimeError::InvalidPermit);
        }
        let unknown = state.is_unknown();
        let needs_guard = details.needs_guard.unwrap_or_else(|| {
            permit.effectful
                && (unknown || (state == ExecutionState::FailedReported && permit.failure_unknown))
        }) || (permit.effectful && unknown);
        let retry = details.retry.unwrap_or({
            if needs_guard || permit.effectful {
                RetryDecision::DenyRetry
            } else {
                RetryDecision::RequiresReconciliation
            }
        });
        if self
            .journal
            .finalize(&permit.invocation_id, state, retry, needs_guard)
            .is_err()
        {
            self.journal_broken.store(true, Ordering::Release);
            self.audit_degraded.store(true, Ordering::Release);
            let audit_event = permit.audit_event(
                ExecutionState::UnknownAfterDispatch,
                Some(RetryDecision::DenyRetry),
            );
            let audit_event_id = audit_event.event_id;
            return Ok(ExecutionResult {
                invocation_id: permit.invocation_id.clone(),
                state: ExecutionState::UnknownAfterDispatch,
                retry_decision: RetryDecision::DenyRetry,
                unknown: true,
                audit_event,
                unresolved_record_id: None,
                reason_code: details.reason_code,
                approval_request: None,
                output_withheld: false,
                withheld_reason: None,
                effect_uncertain: permit.effectful,
                do_not_retry: true,
                model_message: model_metadata(
                    ExecutionState::UnknownAfterDispatch,
                    permit.effectful,
                    permit.failure_unknown,
                    RetryDecision::DenyRetry,
                    details.reason_code,
                )
                .2,
                outcome_certainty: OutcomeCertainty::for_state(
                    ExecutionState::UnknownAfterDispatch,
                ),
                evidence: None,
                error: ResultError::classify(
                    ExecutionState::UnknownAfterDispatch,
                    details.reason_code,
                ),
                audit_event_id,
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
        let mut audit_event = permit.audit_event(state, Some(retry));
        audit_event.reason_code = details.reason_code;
        audit_event.evidence = details.reason_code;
        audit_event.output_withheld = details.output_withheld;
        audit_event.withheld_reason = details.withheld_reason;
        let stored = self
            .audit_cipher
            .encrypt(&audit_event)
            .and_then(|encrypted| {
                self.journal
                    .append_audit(&encrypted)
                    .map_err(|_| crate::audit::AuditCryptoError::Unavailable)
            });
        if stored.is_err() {
            self.audit_degraded.store(true, Ordering::Release);
        }
        let audit_event_id = audit_event.event_id;
        let evidence = audit_event.evidence;
        Ok(ExecutionResult {
            invocation_id: permit.invocation_id.clone(),
            state,
            retry_decision: retry,
            unknown,
            audit_event,
            unresolved_record_id,
            reason_code: details.reason_code,
            approval_request: None,
            output_withheld: details.output_withheld,
            withheld_reason: details.withheld_reason,
            effect_uncertain: model_metadata(
                state,
                permit.effectful,
                permit.failure_unknown,
                retry,
                details.reason_code,
            )
            .0,
            do_not_retry: retry == RetryDecision::DenyRetry,
            model_message: model_metadata(
                state,
                permit.effectful,
                permit.failure_unknown,
                retry,
                details.reason_code,
            )
            .2,
            outcome_certainty: OutcomeCertainty::for_state(state),
            evidence,
            error: ResultError::classify(state, details.reason_code),
            audit_event_id,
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
    use std::sync::Arc;

    use proptest::prelude::*;
    use rusqlite::Connection;

    use super::*;
    use crate::policy::ToolRegistration;
    use crate::state::TenantId;

    #[test]
    fn model_metadata_preserves_ambiguous_effects_and_redacts_reasons() {
        for state in [
            ExecutionState::UnknownAfterDispatch,
            ExecutionState::CancelledAfterDispatch,
            ExecutionState::FailedReported,
        ] {
            let (uncertain, do_not_retry, message) = model_metadata(
                state,
                true,
                true,
                RetryDecision::DenyRetry,
                Some("CANARY_ERROR"),
            );
            assert!(uncertain);
            assert!(do_not_retry);
            assert!(message.is_some_and(|text| text.contains("may have occurred")));
            assert!(!message.is_some_and(|text| text.contains("CANARY_ERROR")));
        }
        assert!(
            !model_metadata(
                ExecutionState::FailedReported,
                true,
                false,
                RetryDecision::DenyRetry,
                None,
            )
            .0
        );
        assert!(
            !model_metadata(
                ExecutionState::Succeeded,
                true,
                false,
                RetryDecision::DenyRetry,
                None,
            )
            .0
        );
        assert_eq!(
            model_metadata(
                ExecutionState::Denied,
                false,
                false,
                RetryDecision::DenyRetry,
                Some("UNRESOLVED_PRIOR_ACTION"),
            )
            .2,
            model_metadata(
                ExecutionState::UnknownAfterDispatch,
                true,
                true,
                RetryDecision::DenyRetry,
                None,
            )
            .2,
        );
    }

    #[cfg(feature = "fault-injection")]
    #[test]
    fn degraded_finalization_keeps_uncertainty_without_unresolved_id() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = open_runtime(&dir.path().join("journal.sqlite"));
        let permit = runtime
            .begin(
                &ToolId("refund".to_owned()),
                br#"{"amount":1}"#,
                "invoice-1",
                &context("alice", "tenant"),
            )
            .unwrap();
        runtime.consume_permit(&permit).unwrap();
        runtime.journal.set_query_only().unwrap();
        let result = runtime
            .finalize(&permit, ExecutionState::Succeeded)
            .unwrap();
        assert_eq!(result.state, ExecutionState::UnknownAfterDispatch);
        assert!(result.unknown);
        assert!(result.effect_uncertain);
        assert!(result.do_not_retry);
        assert!(result.unresolved_record_id.is_none());
    }

    #[test]
    fn reported_failure_keeps_uncertainty_when_guard_lookup_fails() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = open_runtime(&dir.path().join("journal.sqlite"));
        let tool = ToolId("refund".to_owned());
        let permit = runtime
            .begin(
                &tool,
                br#"{"amount":1}"#,
                "invoice-1",
                &context("alice", "tenant"),
            )
            .unwrap();
        runtime.consume_permit(&permit).unwrap();
        runtime.journal.inject_unresolved_lookup_failure();
        let result = runtime
            .finalize(&permit, ExecutionState::FailedReported)
            .unwrap();
        assert_eq!(result.state, ExecutionState::FailedReported);
        assert!(result.effect_uncertain);
        assert!(result.do_not_retry);
        assert!(result.unresolved_record_id.is_none());
        assert_eq!(
            result.outcome_certainty,
            Some(OutcomeCertainty::ReportedFailure)
        );
        assert!(
            result
                .model_message
                .is_some_and(|text| text.contains("may have occurred"))
        );
        let restarted = open_runtime(&dir.path().join("journal.sqlite"));
        assert!(matches!(
            restarted.begin(
                &tool,
                br#"{"amount":2}"#,
                "invoice-1",
                &context("alice", "tenant"),
            ),
            Err(RuntimeError::UnresolvedPriorAction)
        ));
    }

    proptest! {
        #[test]
        fn arbitrary_failure_reason_never_enters_model_message(reason in "[a-zA-Z0-9]{8,64}") {
            let (_, _, message) = model_metadata(
                ExecutionState::UnknownAfterDispatch,
                true,
                true,
                RetryDecision::DenyRetry,
                Some(&reason),
            );
            prop_assert!(!message.is_some_and(|text| text.contains(&reason)));
        }
    }

    #[test]
    fn registered_definition_exposes_no_dispatch_authority() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = open_runtime(&dir.path().join("journal.sqlite"));
        let definition = runtime
            .registered_tool_definition(&ToolId("refund".to_owned()))
            .unwrap();
        assert_eq!(definition.tool_id.0, "refund");
        assert_eq!(definition.name, "Refund");
        assert_eq!(definition.input_schema, serde_json::Value::Bool(true));
        assert!(definition.description.is_none());
        assert!(matches!(
            runtime.registered_tool_definition(&ToolId("absent".to_owned())),
            Err(RuntimeError::InvalidInvocation)
        ));
    }

    #[derive(Debug)]
    struct RequiresApproval;

    impl crate::policy::PolicyEvaluator for RequiresApproval {
        fn evaluate(
            &self,
            _context: &InvocationContext,
            _contract: &crate::contract::ToolContract,
            _arguments: &serde_json::Value,
        ) -> PolicyDecision {
            PolicyDecision::RequireApproval
        }
    }

    #[test]
    fn approval_resumes_once_after_atomic_journal_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let tool = ToolId("approved".to_owned());
        let contract = crate::contract::ToolContract::from_json(br#"{"id":"approved","name":"Approved","source_type":"PYTHON_CALLABLE","source_id":"approved","contract_version":"1","owner":"host","input_schema":{"type":"object"}}"#).unwrap();
        runtime
            .register(ToolRegistration {
                contract,
                allowed_principals: HashSet::from(["alice".to_owned()]),
                policy_version: "policy-1".to_owned(),
                policy_evaluator: Some(Arc::new(RequiresApproval)),
                allowed_approvers: HashMap::from([(
                    TenantId("t1".to_owned()),
                    HashSet::from(["ops".to_owned()]),
                )]),
            })
            .unwrap();
        let alice = context("alice", "t1");
        let pending = match runtime
            .prepare(&tool, br#"{"amount":1}"#, "invoice-1", &alice)
            .unwrap()
        {
            BeginOutcome::Result(result) => result,
            BeginOutcome::Permit(_) => panic!("approval required"),
        };
        assert_eq!(pending.state, ExecutionState::AwaitingApproval);
        assert_eq!(pending.outcome_certainty, None);
        assert_eq!(pending.error, None);
        assert!(pending.approval_request.is_some());
        let connection = Connection::open(&path).unwrap();
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
        assert!(
            runtime
                .issue_approval(&pending.invocation_id, &context("ops", "t2"))
                .is_err()
        );
        let token = runtime
            .issue_approval(&pending.invocation_id, &context("ops", "t1"))
            .unwrap();
        let mut correlated = alice.clone();
        correlated.correlation_id = Some("different-host-correlation".to_owned());
        let permit = match runtime
            .resume(
                &pending.invocation_id,
                &token,
                br#"{"amount":1}"#,
                "invoice-1",
                &correlated,
            )
            .unwrap()
        {
            BeginOutcome::Permit(permit) => permit,
            BeginOutcome::Result(_) => panic!("valid approval must dispatch"),
        };
        runtime.consume_permit(&permit).unwrap();
        let result = runtime
            .finalize(&permit, ExecutionState::Succeeded)
            .unwrap();
        assert_eq!(result.state, ExecutionState::Succeeded);
        let replay = runtime
            .resume(
                &pending.invocation_id,
                &token,
                br#"{"amount":1}"#,
                "invoice-1",
                &alice,
            )
            .unwrap();
        assert!(
            matches!(replay, BeginOutcome::Result(result) if result.state == ExecutionState::Denied)
        );
        let counts: (i64, i64) = connection
            .query_row(
                "SELECT (SELECT COUNT(*) FROM invocations),
                        (SELECT COUNT(*) FROM approval_nonces)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(counts, (1, 1));
    }

    #[test]
    fn stale_policy_and_expired_pending_never_dispatch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let tool = ToolId("approved".to_owned());
        runtime
            .register(ToolRegistration {
                contract: crate::contract::ToolContract::from_json(br#"{"id":"approved","name":"Approved","source_type":"PYTHON_CALLABLE","source_id":"approved","contract_version":"1","owner":"host","input_schema":true}"#).unwrap(),
                allowed_principals: HashSet::from(["alice".to_owned()]),
                policy_version: "v1".to_owned(),
                policy_evaluator: Some(Arc::new(RequiresApproval)),
                allowed_approvers: HashMap::from([(
                    TenantId("t1".to_owned()),
                    HashSet::from(["ops".to_owned()]),
                )]),
            })
            .unwrap();
        let alice = context("alice", "t1");
        let first = match runtime
            .prepare(&tool, br#"{"x":1}"#, "scope", &alice)
            .unwrap()
        {
            BeginOutcome::Result(result) => result,
            BeginOutcome::Permit(_) => panic!("approval required"),
        };
        let first_token = runtime
            .issue_approval(&first.invocation_id, &context("ops", "t1"))
            .unwrap();
        runtime
            .registry
            .write()
            .unwrap()
            .get_mut(&tool)
            .unwrap()
            .policy_version = "v2".to_owned();
        let stale = runtime
            .resume(
                &first.invocation_id,
                &first_token,
                br#"{"x":1}"#,
                "scope",
                &alice,
            )
            .unwrap();
        assert!(
            matches!(stale, BeginOutcome::Result(result) if result.state == ExecutionState::Denied)
        );
        assert!(
            !runtime
                .pending_approvals
                .lock()
                .unwrap()
                .contains_key(&first.invocation_id)
        );

        let second = match runtime
            .prepare(&tool, br#"{"x":1}"#, "scope", &alice)
            .unwrap()
        {
            BeginOutcome::Result(result) => result,
            BeginOutcome::Permit(_) => panic!("approval required"),
        };
        let second_token = runtime
            .issue_approval(&second.invocation_id, &context("ops", "t1"))
            .unwrap();
        runtime
            .pending_approvals
            .lock()
            .unwrap()
            .get_mut(&second.invocation_id)
            .unwrap()
            .request
            .expires_at = 1;
        let expired = runtime
            .resume(
                &second.invocation_id,
                &second_token,
                br#"{"x":1}"#,
                "scope",
                &alice,
            )
            .unwrap();
        assert!(
            matches!(expired, BeginOutcome::Result(result) if result.state == ExecutionState::ApprovalExpired)
        );
        assert_eq!(
            Connection::open(&path)
                .unwrap()
                .query_row("SELECT COUNT(*) FROM invocations", [], |row| row
                    .get::<_, i64>(0),)
                .unwrap(),
            0
        );
    }

    fn context(principal: &str, tenant: &str) -> InvocationContext {
        InvocationContext {
            principal_id: principal.to_owned(),
            agent_id: "agent".to_owned(),
            tenant_id: TenantId(tenant.to_owned()),
            metadata: serde_json::Value::Null,
            intent_id: None,
            session_id: None,
            correlation_id: None,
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
                policy_version: crate::policy::BUILTIN_POLICY_VERSION.to_owned(),
                policy_evaluator: None,
                allowed_approvers: Default::default(),
            })
            .unwrap();
        runtime
    }

    #[test]
    fn correlation_hint_is_bounded_before_policy_or_dispatch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let mut host = context("alice", "tenant");
        host.correlation_id = Some("x".repeat(257));
        assert!(matches!(
            runtime.preflight(&ToolId("refund".to_owned()), br#"{}"#, "scope", &host),
            Err(RuntimeError::InvalidInvocation)
        ));
        let count: i64 = Connection::open(path)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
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
            policy_version: crate::policy::BUILTIN_POLICY_VERSION.to_owned(),
            policy_evaluator: None,
            allowed_approvers: Default::default(),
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
        assert_eq!(
            result.outcome_certainty,
            Some(OutcomeCertainty::ConfirmedNoEffect)
        );
        assert_eq!(
            result.error.map(|error| error.category),
            Some(crate::state::ResultErrorCategory::InvalidInput)
        );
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
        assert!(result.effect_uncertain);
        assert!(result.do_not_retry);
        assert_eq!(result.outcome_certainty, Some(OutcomeCertainty::Unknown));
        assert_eq!(result.audit_event_id, result.audit_event.event_id);
        assert!(
            result
                .model_message
                .is_some_and(|text| text.contains("may have occurred"))
        );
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
        assert!(result.effect_uncertain);
        assert!(result.do_not_retry);
        assert_eq!(
            result.outcome_certainty,
            Some(OutcomeCertainty::ReportedFailure)
        );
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

    #[test]
    fn preflight_has_no_dispatch_and_requires_matching_lease() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let tool = ToolId("refund".to_owned());
        let alice = context("alice", "t1");
        let ready = match runtime
            .preflight(&tool, br#"{"amount":1}"#, "invoice-1", &alice)
            .unwrap()
        {
            PreflightOutcome::Ready(value) => value,
            PreflightOutcome::Result(_) => panic!("allowed call expected"),
        };
        let connection = Connection::open(&path).unwrap();
        let count: i64 = connection
            .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
        let wrong = runtime
            .acquire_lease(&InvocationId("other".to_owned()), &tool)
            .unwrap();
        assert!(matches!(
            runtime.finish_preflight(
                &ready,
                &wrong,
                br#"{"amount":1}"#,
                "invoice-1",
                &alice,
                Duration::from_secs(1)
            ),
            Err(RuntimeError::InvalidPermit)
        ));
        drop(wrong);
        let lease = runtime.acquire_lease(ready.invocation_id(), &tool).unwrap();
        let outcome = runtime
            .finish_preflight(
                &ready,
                &lease,
                br#"{"amount":1}"#,
                "invoice-1",
                &alice,
                Duration::from_secs(1),
            )
            .unwrap();
        let permit = match outcome {
            BeginOutcome::Permit(value) => value,
            BeginOutcome::Result(_) => panic!("permit expected"),
        };
        assert!(matches!(
            runtime.finish_preflight(
                &ready,
                &lease,
                br#"{"amount":1}"#,
                "invoice-1",
                &alice,
                Duration::from_secs(1)
            ),
            Err(RuntimeError::InvalidPermit)
        ));
        runtime.consume_permit(&permit).unwrap();
        assert_eq!(
            runtime
                .finalize(&permit, ExecutionState::Succeeded)
                .unwrap()
                .state,
            ExecutionState::Succeeded
        );
    }

    #[test]
    fn admission_counts_and_releases_actual_lifetimes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let mut runtime = open_runtime(&path);
        runtime.set_admission_limits(2, 1).unwrap();
        let tool = ToolId("refund".to_owned());
        let first = runtime
            .acquire_lease(&InvocationId("one".to_owned()), &tool)
            .unwrap();
        let held = first.clone();
        assert!(matches!(
            runtime.acquire_lease(&InvocationId("two".to_owned()), &tool),
            Err(RuntimeError::Overloaded)
        ));
        drop(first);
        assert!(matches!(
            runtime.acquire_lease(&InvocationId("two".to_owned()), &tool),
            Err(RuntimeError::Overloaded)
        ));
        drop(held);
        assert!(
            runtime
                .acquire_lease(&InvocationId("two".to_owned()), &tool)
                .is_ok()
        );
    }

    #[derive(Debug)]
    struct MutablePolicy(Arc<AtomicBool>);

    impl crate::policy::PolicyEvaluator for MutablePolicy {
        fn evaluate(
            &self,
            _: &InvocationContext,
            _: &crate::contract::ToolContract,
            _: &serde_json::Value,
        ) -> PolicyDecision {
            if self.0.load(Ordering::Acquire) {
                PolicyDecision::Allow
            } else {
                PolicyDecision::Deny
            }
        }
    }

    #[test]
    fn final_recheck_denies_changed_policy_without_journaling() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let allowed = Arc::new(AtomicBool::new(true));
        runtime.register(ToolRegistration {
            contract: crate::contract::ToolContract::from_json(br#"{"id":"dynamic","name":"Dynamic","source_type":"PYTHON_CALLABLE","source_id":"dynamic","contract_version":"1","owner":"host","input_schema":true}"#).unwrap(),
            allowed_principals: HashSet::from(["alice".to_owned()]),
            policy_version: "dynamic-v1".to_owned(),
            policy_evaluator: Some(Arc::new(MutablePolicy(Arc::clone(&allowed)))),
            allowed_approvers: Default::default(),
        }).unwrap();
        let tool = ToolId("dynamic".to_owned());
        let alice = context("alice", "t1");
        let ready = match runtime.preflight(&tool, b"{}", "scope", &alice).unwrap() {
            PreflightOutcome::Ready(value) => value,
            PreflightOutcome::Result(_) => panic!("allowed preflight expected"),
        };
        let lease = runtime.acquire_lease(ready.invocation_id(), &tool).unwrap();
        allowed.store(false, Ordering::Release);
        let result = runtime
            .finish_preflight(
                &ready,
                &lease,
                b"{}",
                "scope",
                &alice,
                Duration::from_secs(1),
            )
            .unwrap();
        assert!(
            matches!(result, BeginOutcome::Result(value) if value.state == ExecutionState::Denied)
        );
        let count: i64 = Connection::open(path)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn elapsed_deadline_prevents_dispatch_after_admission() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let tool = ToolId("refund".to_owned());
        let alice = context("alice", "t1");
        let ready = match runtime.preflight(&tool, b"{}", "scope", &alice).unwrap() {
            PreflightOutcome::Ready(value) => value,
            PreflightOutcome::Result(_) => panic!("allowed preflight expected"),
        };
        let lease = runtime.acquire_lease(ready.invocation_id(), &tool).unwrap();
        let result = runtime
            .finish_preflight(&ready, &lease, b"{}", "scope", &alice, Duration::ZERO)
            .unwrap();
        assert!(
            matches!(result, BeginOutcome::Result(value) if value.state == ExecutionState::FailedPreDispatch)
        );
        let count: i64 = Connection::open(path)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn final_journal_lock_fails_closed_after_preflight() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let tool = ToolId("refund".to_owned());
        let alice = context("alice", "t1");
        let ready = match runtime.preflight(&tool, b"{}", "scope", &alice).unwrap() {
            PreflightOutcome::Ready(value) => value,
            PreflightOutcome::Result(_) => panic!("allowed preflight expected"),
        };
        let lease = runtime.acquire_lease(ready.invocation_id(), &tool).unwrap();
        let locker = Connection::open(&path).unwrap();
        locker.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert!(matches!(
            runtime.finish_preflight(
                &ready,
                &lease,
                b"{}",
                "scope",
                &alice,
                Duration::from_secs(1)
            ),
            Err(RuntimeError::JournalBeforeDispatch)
        ));
        locker.execute_batch("ROLLBACK").unwrap();
        let count: i64 = locker
            .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn final_journal_full_and_read_only_fail_closed() {
        for mode in ["full", "read_only"] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("journal.sqlite");
            let runtime = open_runtime(&path);
            let tool = ToolId("refund".to_owned());
            let alice = context("alice", "t1");
            let ready = match runtime.preflight(&tool, b"{}", "scope", &alice).unwrap() {
                PreflightOutcome::Ready(value) => value,
                PreflightOutcome::Result(_) => panic!("allowed preflight expected"),
            };
            let lease = runtime.acquire_lease(ready.invocation_id(), &tool).unwrap();
            match mode {
                "full" => runtime.journal.inject_full_next_write(),
                "read_only" => runtime.journal.set_query_only().unwrap(),
                _ => panic!("unknown test mode"),
            }
            assert!(matches!(
                runtime.finish_preflight(
                    &ready,
                    &lease,
                    b"{}",
                    "scope",
                    &alice,
                    Duration::from_secs(1)
                ),
                Err(RuntimeError::JournalBeforeDispatch)
            ));
            let count: i64 = Connection::open(path)
                .unwrap()
                .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
                .unwrap();
            assert_eq!(count, 0);
        }
    }

    #[test]
    fn stopped_preflight_is_terminal_without_a_dispatch_row() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime = open_runtime(&path);
        let tool = ToolId("refund".to_owned());
        let alice = context("alice", "t1");
        let ready = match runtime
            .preflight(&tool, br#"{"amount":1}"#, "invoice-1", &alice)
            .unwrap()
        {
            PreflightOutcome::Ready(value) => value,
            PreflightOutcome::Result(_) => panic!("ready expected"),
        };
        let result = runtime
            .stop_pre_dispatch(
                Some(&ready),
                &tool,
                None,
                &alice,
                PreDispatchStop::Cancelled,
            )
            .unwrap();
        assert_eq!(result.state, ExecutionState::CancelledPreDispatch);
        assert!(!result.unknown);
        let lease = runtime.acquire_lease(ready.invocation_id(), &tool).unwrap();
        assert!(matches!(
            runtime.finish_preflight(
                &ready,
                &lease,
                br#"{"amount":1}"#,
                "invoice-1",
                &alice,
                Duration::from_secs(1)
            ),
            Err(RuntimeError::InvalidPermit)
        ));
        let count: i64 = Connection::open(path)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn withholding_does_not_change_confirmed_outcome() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = open_runtime(&dir.path().join("journal.sqlite"));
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
            .finalize_with_output(
                &permit,
                ExecutionState::Succeeded,
                Some(OutputWithholding::TooLarge),
            )
            .unwrap();
        assert_eq!(result.state, ExecutionState::Succeeded);
        assert!(!result.unknown);
        assert!(result.output_withheld);
        assert_eq!(result.withheld_reason, Some("OUTPUT_TOO_LARGE"));
        assert!(result.audit_event.output_withheld);
        assert_eq!(result.audit_event.withheld_reason, Some("OUTPUT_TOO_LARGE"));
        assert_eq!(
            result.outcome_certainty,
            Some(OutcomeCertainty::ConfirmedSuccess)
        );
        assert_eq!(result.error, None);
        assert_eq!(result.audit_event_id, result.audit_event.event_id);
        assert_eq!(result.unresolved_record_id, None);
        assert!(!result.effect_uncertain);
    }

    #[test]
    fn mcp_retry_checks_window_deadline_and_preserves_prior_unknown() {
        use crate::audit::EncryptedAuditEvent;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let mut runtime =
            Runtime::open(&path, "key-1".into(), vec![7; 32], HashSet::new()).unwrap();
        runtime.set_mcp_max_retries(2).unwrap();
        let contract = crate::contract::ToolContract::from_json(
            br#"{"id":"server/tool","name":"tool","source_type":"MCP","source_id":"server","contract_version":"1","owner":"host","input_schema":true,"idempotency":{"mode":"HEADER","parameter":"Idempotency-Key","guarantee":"PROVIDER_ENFORCED","window_ms":1000}}"#,
        ).unwrap();
        let hashes = runtime
            .register(ToolRegistration::allowlist_only(
                contract,
                HashSet::from(["alice".into()]),
            ))
            .unwrap();
        let tool = ToolId("server/tool".into());
        let tenant = TenantId("tenant".into());
        let pin = ContractPin {
            hashes,
            contract_version: "1".into(),
        };
        SqliteJournal::open(&path, "key-1")
            .unwrap()
            .review_contract_pin(
                &tenant,
                &tool,
                None,
                &pin,
                "reviewer",
                &EncryptedAuditEvent {
                    event_id: Uuid::new_v4(),
                    tenant_id: tenant.clone(),
                    key_id: "key-1".into(),
                    nonce: [1; 24],
                    ciphertext: vec![2; 32],
                },
            )
            .unwrap();
        runtime
            .configure_mcp_review(
                &tenant,
                &tool,
                HashSet::from(["reviewer".into()]),
                DriftPolicies::default(),
                false,
            )
            .unwrap();
        runtime.observe_mcp_contract(&tenant, &tool, pin).unwrap();
        let mut host = context("alice", "tenant");
        host.intent_id = Some("intent".into());
        let mut first = runtime.begin(&tool, br#"{}"#, "scope", &host).unwrap();
        runtime.consume_permit(&first).unwrap();
        let first_result = runtime
            .finalize_mcp(&first, McpEvidence::IncompleteWireLimit, false)
            .unwrap();
        assert_eq!(first_result.state, ExecutionState::UnknownAfterDispatch);
        assert_eq!(first_result.retry_decision, RetryDecision::AllowRetry);
        assert!(first_result.output_withheld);
        assert_eq!(first_result.reason_code, Some("WIRE_LIMIT_INCOMPLETE"));
        assert!(matches!(
            runtime.authorize_mcp_retry_at(&first, br#"{}"#, "scope", &host, first.deadline),
            Err(RuntimeError::Denied)
        ));
        first.deadline = first.first_dispatch + Duration::from_secs(120);
        assert!(matches!(
            runtime.authorize_mcp_retry_at(
                &first,
                br#"{}"#,
                "scope",
                &host,
                first.first_dispatch + Duration::from_millis(1000),
            ),
            Err(RuntimeError::Denied)
        ));
        let retry = runtime
            .authorize_mcp_retry(&first, br#"{}"#, "scope", &host)
            .unwrap();
        runtime.consume_permit(&retry).unwrap();
        let result = runtime
            .finalize_mcp(&retry, McpEvidence::UnexpectedInputRequired, false)
            .unwrap();
        assert_eq!(result.state, ExecutionState::UnknownAfterDispatch);
        assert!(result.unknown);
        assert_eq!(result.retry_decision, RetryDecision::DenyRetry);
        assert!(matches!(
            runtime.authorize_mcp_retry(&retry, br#"{}"#, "scope", &host),
            Err(RuntimeError::Denied)
        ));
        assert!(
            runtime
                .journal
                .has_unresolved(&tenant, &tool, &first.scope_hmac)
                .unwrap()
        );
    }
}
