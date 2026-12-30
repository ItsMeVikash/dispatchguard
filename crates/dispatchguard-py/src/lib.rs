use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock, mpsc};
use std::time::Duration;

use dispatchguard_core::audit::AuditEvent;
use dispatchguard_core::contract::{
    McpToolDefinition, SourceType, ToolContract, TrustedMcpContractConfig,
};
use dispatchguard_core::drift::{DriftDecision, DriftPolicies, DriftPolicy};
use dispatchguard_core::fingerprint::{ContractDigest, ContractHashes};
use dispatchguard_core::journal::sqlite::ContractPin;
use dispatchguard_core::policy::{
    BUILTIN_POLICY_VERSION, InvocationContext, PolicyDecision, PolicyEvaluator, ToolRegistration,
};
use dispatchguard_core::retry::McpEvidence;
use dispatchguard_core::runtime::{
    AdmissionLease, BeginOutcome, DispatchPermit, ExecutionResult, OutputWithholding,
    PreDispatchStop, Preflight, PreflightOutcome, Runtime, RuntimeError,
};
use dispatchguard_core::schema::{MAX_JSON_DEPTH, MAX_SCHEMA_BYTES};
use dispatchguard_core::state::{ExecutionState, ResolutionOutcome, TenantId, ToolId};
use dispatchguard_core::strict_json::{
    parse_bounded_json, parse_strict_json, validate_framework_json,
};
use pyo3::create_exception;
use pyo3::exceptions::PyException;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};

const MAX_POLICY_METADATA_BYTES: usize = 16_384;
type PinTuple = (String, String, String, String);
type DriftTuple = (bool, bool, bool, bool, &'static str, PinTuple, PinTuple);

struct PythonPolicy {
    callback: Arc<Py<PyAny>>,
    pool: Arc<PolicyWorkerPool>,
    in_flight: Arc<AtomicUsize>,
    capacity: usize,
    timeout: Duration,
}

struct PolicyJob {
    callback: Arc<Py<PyAny>>,
    context: String,
    arguments: String,
    reply: mpsc::SyncSender<Option<String>>,
    in_flight: Arc<AtomicUsize>,
}

struct PolicyWorker {
    sender: mpsc::SyncSender<PolicyJob>,
    reserved: Arc<AtomicBool>,
}

#[derive(Default)]
struct PolicyWorkerPool {
    workers: RwLock<Vec<PolicyWorker>>,
    next_worker: AtomicUsize,
}

impl PolicyWorkerPool {
    fn ensure_capacity(&self, capacity: usize) -> Result<(), RuntimeError> {
        let mut workers = self
            .workers
            .write()
            .map_err(|_| RuntimeError::Unavailable)?;
        while workers.len() < capacity {
            let (sender, receiver) = mpsc::sync_channel::<PolicyJob>(1);
            let reserved = Arc::new(AtomicBool::new(false));
            let worker_reserved = Arc::clone(&reserved);
            std::thread::Builder::new()
                .name("dispatchguard-policy".to_owned())
                .spawn(move || {
                    while let Ok(job) = receiver.recv() {
                        let decision = catch_unwind(AssertUnwindSafe(|| {
                            Python::attach(|py| {
                                job.callback
                                    .bind(py)
                                    .call1((job.context, job.arguments))
                                    .ok()
                                    .and_then(|value| value.extract::<String>().ok())
                            })
                        }))
                        .ok()
                        .flatten();
                        job.in_flight.fetch_sub(1, Ordering::AcqRel);
                        worker_reserved.store(false, Ordering::Release);
                        let _ = job.reply.send(decision);
                    }
                })
                .map_err(|_| RuntimeError::Unavailable)?;
            workers.push(PolicyWorker { sender, reserved });
        }
        Ok(())
    }

    fn dispatch(&self, job: PolicyJob) -> Result<(), PolicyJob> {
        let Ok(workers) = self.workers.read() else {
            return Err(job);
        };
        let count = workers.len();
        if count == 0 {
            return Err(job);
        }
        let start = self.next_worker.fetch_add(1, Ordering::Relaxed) % count;
        let mut pending = job;
        for offset in 0..count {
            let worker = &workers[(start + offset) % count];
            if worker
                .reserved
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                continue;
            }
            match worker.sender.try_send(pending) {
                Ok(()) => return Ok(()),
                Err(mpsc::TrySendError::Full(job) | mpsc::TrySendError::Disconnected(job)) => {
                    worker.reserved.store(false, Ordering::Release);
                    pending = job;
                }
            }
        }
        Err(pending)
    }
}

impl PythonPolicy {
    fn new(
        callback: Py<PyAny>,
        pool: Arc<PolicyWorkerPool>,
        capacity: usize,
        timeout: Duration,
    ) -> Result<Self, RuntimeError> {
        pool.ensure_capacity(capacity)?;
        Ok(Self {
            callback: Arc::new(callback),
            pool,
            in_flight: Arc::new(AtomicUsize::new(0)),
            capacity,
            timeout,
        })
    }
}

impl std::fmt::Debug for PythonPolicy {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PythonPolicy")
    }
}

impl PolicyEvaluator for PythonPolicy {
    fn evaluate(
        &self,
        context: &InvocationContext,
        _contract: &ToolContract,
        arguments: &serde_json::Value,
    ) -> PolicyDecision {
        if self
            .in_flight
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < self.capacity).then_some(active + 1)
            })
            .is_err()
        {
            return PolicyDecision::Deny;
        }
        let encoded_context = serde_json::json!({
            "principal_id": context.principal_id,
            "agent_id": context.agent_id,
            "tenant_id": context.tenant_id.0,
            "metadata": context.metadata,
            "intent_id": context.intent_id,
            "session_id": context.session_id,
            "correlation_id": context.correlation_id,
        })
        .to_string();
        let encoded_arguments = arguments.to_string();
        let (reply, receiver) = mpsc::sync_channel(1);
        let job = PolicyJob {
            callback: Arc::clone(&self.callback),
            context: encoded_context,
            arguments: encoded_arguments,
            reply,
            in_flight: Arc::clone(&self.in_flight),
        };
        if self.pool.dispatch(job).is_err() {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            return PolicyDecision::Deny;
        }
        match receiver.recv_timeout(self.timeout) {
            Ok(Some(value)) => match value.as_str() {
                "ALLOW" => PolicyDecision::Allow,
                "REQUIRE_APPROVAL" => PolicyDecision::RequireApproval,
                "DENY" => PolicyDecision::Deny,
                _ => PolicyDecision::Deny,
            },
            Ok(None) | Err(_) => PolicyDecision::Deny,
        }
    }
}

create_exception!(_native, DispatchGuardError, PyException);
create_exception!(_native, InvalidInvocationError, DispatchGuardError);
create_exception!(_native, InvalidContractError, DispatchGuardError);
create_exception!(_native, DuplicateToolError, DispatchGuardError);
create_exception!(_native, DispatchDeniedError, DispatchGuardError);
create_exception!(_native, JournalUnavailableError, DispatchGuardError);
create_exception!(_native, UnknownOutcomeError, DispatchGuardError);
create_exception!(_native, InvalidPermitError, DispatchGuardError);
create_exception!(_native, PanicContainedError, DispatchGuardError);

fn coded_error<T: pyo3::type_object::PyTypeInfo>(
    py: Python<'_>,
    code: &'static str,
    message: &'static str,
) -> PyErr {
    let error = PyErr::new::<T, _>(message);
    let _ = error.value(py).setattr("code", code);
    if code == "DENIED" || code == "UNRESOLVED_PRIOR_ACTION" {
        let _ = error.value(py).setattr("state", "DENIED");
    }
    if code == "UNKNOWN_AFTER_DISPATCH" {
        let _ = error.value(py).setattr("unknown", true);
        let _ = error.value(py).setattr("do_not_retry", true);
    }
    error
}

fn map_error(py: Python<'_>, error: RuntimeError) -> PyErr {
    match error {
        RuntimeError::InvalidContract => {
            coded_error::<InvalidContractError>(py, "INVALID_CONTRACT", "invalid tool contract")
        }
        RuntimeError::DuplicateTool => {
            coded_error::<DuplicateToolError>(py, "DUPLICATE_TOOL", "tool already registered")
        }
        RuntimeError::InvalidInvocation | RuntimeError::InvalidKey => {
            coded_error::<InvalidInvocationError>(py, "INVALID_INVOCATION", "invalid invocation")
        }
        RuntimeError::IdempotencyConflict => coded_error::<InvalidInvocationError>(
            py,
            "IDEMPOTENCY_CONFLICT",
            "idempotency key conflicts with prior arguments",
        ),
        RuntimeError::Denied => coded_error::<DispatchDeniedError>(py, "DENIED", "dispatch denied"),
        RuntimeError::UnresolvedPriorAction => coded_error::<DispatchDeniedError>(
            py,
            "UNRESOLVED_PRIOR_ACTION",
            "unresolved prior action",
        ),
        RuntimeError::JournalBeforeDispatch => coded_error::<JournalUnavailableError>(
            py,
            "JOURNAL_UNAVAILABLE",
            "journal unavailable before dispatch",
        ),
        RuntimeError::UnknownAfterDispatch => coded_error::<UnknownOutcomeError>(
            py,
            "UNKNOWN_AFTER_DISPATCH",
            "unknown outcome after dispatch",
        ),
        RuntimeError::InvalidPermit => {
            coded_error::<InvalidPermitError>(py, "INVALID_PERMIT", "invalid dispatch permit")
        }
        RuntimeError::Unavailable => {
            coded_error::<PanicContainedError>(py, "RUNTIME_UNAVAILABLE", "runtime unavailable")
        }
        RuntimeError::PanicBeforeDispatch => coded_error::<PanicContainedError>(
            py,
            "PANIC_CONTAINED",
            "native panic contained before dispatch",
        ),
        RuntimeError::Overloaded => {
            coded_error::<DispatchDeniedError>(py, "OVERLOADED", "callable admission overloaded")
        }
    }
}

fn catch_before<T, F>(py: Python<'_>, operation: F) -> PyResult<T>
where
    T: Send,
    F: FnOnce() -> Result<T, RuntimeError> + Send,
{
    match py.detach(move || catch_unwind(AssertUnwindSafe(operation))) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(map_error(py, error)),
        Err(_) => Err(coded_error::<PanicContainedError>(
            py,
            "PANIC_CONTAINED",
            "native panic contained before dispatch",
        )),
    }
}

fn parse_state(value: &str) -> Option<ExecutionState> {
    match value {
        "SUCCEEDED" => Some(ExecutionState::Succeeded),
        "FAILED_PRE_DISPATCH" => Some(ExecutionState::FailedPreDispatch),
        "FAILED_REPORTED" => Some(ExecutionState::FailedReported),
        "UNKNOWN_AFTER_DISPATCH" => Some(ExecutionState::UnknownAfterDispatch),
        "CANCELLED_AFTER_DISPATCH" => Some(ExecutionState::CancelledAfterDispatch),
        _ => None,
    }
}

fn parse_stop(value: &str) -> Option<PreDispatchStop> {
    match value {
        "DEADLINE_EXCEEDED" => Some(PreDispatchStop::Deadline),
        "CANCELLED_PRE_DISPATCH" => Some(PreDispatchStop::Cancelled),
        "OVERLOADED" => Some(PreDispatchStop::Overloaded),
        "CREDENTIAL_UNAVAILABLE" => Some(PreDispatchStop::CredentialUnavailable),
        _ => None,
    }
}

fn parse_withholding(value: &str) -> Option<OutputWithholding> {
    match value {
        "OUTPUT_TOO_LARGE" => Some(OutputWithholding::TooLarge),
        "OUTPUT_NOT_JSON" => Some(OutputWithholding::NotJson),
        "OUTPUT_NORMALIZATION_TIMEOUT" => Some(OutputWithholding::NormalizationTimeout),
        _ => None,
    }
}

fn parse_resolution(value: &str) -> Option<ResolutionOutcome> {
    match value {
        "APPLIED" => Some(ResolutionOutcome::Applied),
        "NOT_APPLIED" => Some(ResolutionOutcome::NotApplied),
        "ABANDONED" => Some(ResolutionOutcome::Abandoned),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_registration(
    contract: Vec<u8>,
    expected_source: SourceType,
    allowed_principals: Vec<String>,
    policy_callback: Option<Py<PyAny>>,
    policy_version: Option<String>,
    allowed_approvers: Option<Vec<(String, Vec<String>)>>,
    policy_timeout_ms: u64,
    policy_workers: usize,
    policy_pool: Arc<PolicyWorkerPool>,
) -> Result<ToolRegistration, RuntimeError> {
    if !(1..=10_000).contains(&policy_timeout_ms) || !(1..=32).contains(&policy_workers) {
        return Err(RuntimeError::InvalidContract);
    }
    let contract = ToolContract::from_json(&contract).map_err(|_| RuntimeError::InvalidContract)?;
    if contract.source_type() != expected_source {
        return Err(RuntimeError::InvalidContract);
    }
    let (policy_version, policy_evaluator): (String, Option<Arc<dyn PolicyEvaluator>>) =
        match policy_callback {
            Some(callback) => (
                policy_version.ok_or(RuntimeError::InvalidContract)?,
                Some(Arc::new(PythonPolicy::new(
                    callback,
                    policy_pool,
                    policy_workers,
                    Duration::from_millis(policy_timeout_ms),
                )?)),
            ),
            None => (BUILTIN_POLICY_VERSION.to_owned(), None),
        };
    let allowed_approvers = allowed_approvers
        .unwrap_or_default()
        .into_iter()
        .map(|(tenant, approvers)| {
            (
                TenantId(tenant),
                approvers.into_iter().collect::<HashSet<_>>(),
            )
        })
        .collect::<HashMap<_, _>>();
    Ok(ToolRegistration {
        contract,
        allowed_principals: allowed_principals.into_iter().collect(),
        policy_version,
        policy_evaluator,
        allowed_approvers,
    })
}

fn hashes_to_hex(
    hashes: dispatchguard_core::fingerprint::ContractHashes,
) -> (String, String, String) {
    (
        hashes.server_structural_hash.to_hex(),
        hashes.server_semantic_hash.to_hex(),
        hashes.local_contract_hash.to_hex(),
    )
}

fn parse_digest(value: &str) -> Result<ContractDigest, RuntimeError> {
    if value.len() != 64 || !value.is_ascii() {
        return Err(RuntimeError::InvalidContract);
    }
    let mut bytes = [0_u8; 32];
    for (index, slot) in bytes.iter_mut().enumerate() {
        let pair = value
            .get(index * 2..index * 2 + 2)
            .ok_or(RuntimeError::InvalidContract)?;
        *slot = u8::from_str_radix(pair, 16).map_err(|_| RuntimeError::InvalidContract)?;
    }
    Ok(ContractDigest::from_bytes(bytes))
}

fn parse_pin(value: PinTuple) -> Result<ContractPin, RuntimeError> {
    Ok(ContractPin {
        hashes: ContractHashes {
            server_structural_hash: parse_digest(&value.0)?,
            server_semantic_hash: parse_digest(&value.1)?,
            local_contract_hash: parse_digest(&value.2)?,
        },
        contract_version: value.3,
    })
}

fn pin_to_tuple(pin: ContractPin) -> PinTuple {
    let (structural, semantic, local) = hashes_to_hex(pin.hashes);
    (structural, semantic, local, pin.contract_version)
}

fn parse_drift_policy(value: &str) -> Result<DriftPolicy, RuntimeError> {
    match value {
        "REJECT" => Ok(DriftPolicy::Reject),
        "REQUIRE_REVIEW" => Ok(DriftPolicy::RequireReview),
        "ACCEPT_WITH_AUDIT" => Ok(DriftPolicy::AcceptWithAudit),
        _ => Err(RuntimeError::InvalidContract),
    }
}

fn drift_decision_name(value: DriftDecision) -> &'static str {
    match value {
        DriftDecision::Exact => "EXACT",
        DriftDecision::Reject => "REJECT",
        DriftDecision::RequireReview => "REQUIRE_REVIEW",
        DriftDecision::AcceptWithAudit => "ACCEPT_WITH_AUDIT",
        DriftDecision::LocalVersionUpdate => "LOCAL_VERSION_UPDATE",
    }
}

fn parse_mcp_evidence(
    value: &str,
    http_status: Option<u16>,
    protocol_code: Option<i32>,
) -> Result<McpEvidence, RuntimeError> {
    let no_status = http_status.is_none() && protocol_code.is_none();
    match value {
        "PROVEN_LOCAL_BEFORE_WRITE" if no_status => Ok(McpEvidence::ProvenLocalBeforeWrite),
        "VERIFIED_SERVER_REJECTION" if http_status.is_some() => {
            Ok(McpEvidence::VerifiedServerRejection {
                http_status: http_status.ok_or(RuntimeError::InvalidInvocation)?,
                code: protocol_code,
            })
        }
        "HTTP_STATUS" if http_status.is_some() && protocol_code.is_none() => Ok(
            McpEvidence::HttpStatus(http_status.ok_or(RuntimeError::InvalidInvocation)?),
        ),
        "TRANSPORT_INTERRUPTED" if no_status => Ok(McpEvidence::TransportInterrupted),
        "CALLER_CANCELLED" if no_status => Ok(McpEvidence::CallerCancelled),
        "CALLER_TIMEOUT" if no_status => Ok(McpEvidence::CallerTimeout),
        "INCOMPLETE_WIRE_LIMIT" if no_status => Ok(McpEvidence::IncompleteWireLimit),
        "TOOL_SUCCESS" if no_status => Ok(McpEvidence::ToolResult { is_error: false }),
        "TOOL_ERROR" if no_status => Ok(McpEvidence::ToolResult { is_error: true }),
        "UNEXPECTED_INPUT_REQUIRED" if no_status => Ok(McpEvidence::UnexpectedInputRequired),
        "UNLISTED_PROTOCOL_ERROR" if no_status => Ok(McpEvidence::UnlistedProtocolError),
        _ => Err(RuntimeError::InvalidInvocation),
    }
}

#[pyclass(name = "NativePermit", module = "dispatchguard._native")]
struct NativePermit {
    inner: Arc<DispatchPermit>,
}

#[pyclass(name = "NativePreflight", module = "dispatchguard._native")]
struct NativePreflight {
    inner: Arc<Preflight>,
}

#[pymethods]
impl NativePreflight {
    #[getter]
    fn invocation_id(&self) -> String {
        self.inner.invocation_id().0.clone()
    }

    #[getter]
    fn tool_id(&self) -> String {
        self.inner.tool_id().0.clone()
    }
}

#[pyclass(name = "NativeLease", module = "dispatchguard._native")]
struct NativeLease {
    inner: AdmissionLease,
}

#[pymethods]
impl NativePermit {
    #[getter]
    fn invocation_id(&self) -> String {
        self.inner.invocation_id().0.clone()
    }

    fn pre_dispatch_audit<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        audit_dict(
            py,
            &self.inner.audit_event(ExecutionState::Dispatching, None),
        )
    }
}

#[pyclass(name = "NativeResult", module = "dispatchguard._native")]
struct NativeResult {
    inner: ExecutionResult,
}

#[pymethods]
impl NativeResult {
    #[getter]
    fn invocation_id(&self) -> String {
        self.inner.invocation_id.0.clone()
    }

    #[getter]
    fn state(&self) -> &'static str {
        self.inner.state.as_db_str()
    }

    #[getter]
    fn unknown(&self) -> bool {
        self.inner.unknown
    }

    #[getter]
    fn retry_decision(&self) -> &'static str {
        self.inner.retry_decision.as_db_str()
    }

    #[getter]
    fn unresolved_record_id(&self) -> Option<i64> {
        self.inner.unresolved_record_id
    }

    #[getter]
    fn reason_code(&self) -> Option<&'static str> {
        self.inner.reason_code
    }

    #[getter]
    fn output_withheld(&self) -> bool {
        self.inner.output_withheld
    }

    #[getter]
    fn withheld_reason(&self) -> Option<&'static str> {
        self.inner.withheld_reason
    }

    #[getter]
    fn effect_uncertain(&self) -> bool {
        self.inner.effect_uncertain
    }

    #[getter]
    fn do_not_retry(&self) -> bool {
        self.inner.do_not_retry
    }

    #[getter]
    fn model_message(&self) -> Option<&'static str> {
        self.inner.model_message
    }

    #[getter]
    fn outcome_certainty(&self) -> Option<&'static str> {
        self.inner
            .outcome_certainty
            .map(|certainty| certainty.as_str())
    }

    #[getter]
    fn evidence(&self) -> Option<&'static str> {
        self.inner.evidence
    }

    #[getter]
    fn error(&self) -> Option<(&'static str, Option<&'static str>)> {
        self.inner
            .error
            .map(|error| (error.category.as_str(), error.code))
    }

    #[getter]
    fn audit_event_id(&self) -> String {
        self.inner.audit_event_id.to_string()
    }

    #[getter]
    fn approval_request<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyDict>>> {
        let Some(request) = &self.inner.approval_request else {
            return Ok(None);
        };
        let value = PyDict::new(py);
        value.set_item("invocation_id", &request.invocation_id.0)?;
        value.set_item("tool_id", &request.tool_id.0)?;
        value.set_item("principal_id", &request.principal_id)?;
        value.set_item("agent_id", &request.agent_id)?;
        value.set_item("tenant_id", &request.tenant_id.0)?;
        value.set_item("arguments_hash", &request.arguments_hash)?;
        value.set_item(
            "server_structural_hash",
            request.hashes.server_structural_hash.to_hex(),
        )?;
        value.set_item(
            "server_semantic_hash",
            request.hashes.server_semantic_hash.to_hex(),
        )?;
        value.set_item(
            "local_contract_hash",
            request.hashes.local_contract_hash.to_hex(),
        )?;
        value.set_item("policy_version", &request.policy_version)?;
        value.set_item("expires_at", request.expires_at)?;
        Ok(Some(value))
    }

    #[getter]
    fn audit_event<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        audit_dict(py, &self.inner.audit_event)
    }
}

fn audit_dict<'py>(py: Python<'py>, event: &AuditEvent) -> PyResult<Bound<'py, PyDict>> {
    let value = PyDict::new(py);
    value.set_item("event_id", event.event_id.to_string())?;
    value.set_item("invocation_id", &event.invocation_id.0)?;
    value.set_item("tool_id", &event.tool_id.0)?;
    value.set_item("tenant_id", &event.tenant_id.0)?;
    value.set_item("principal_id", &event.principal_id)?;
    value.set_item("agent_id", &event.agent_id)?;
    value.set_item("state", event.state.as_db_str())?;
    value.set_item("unknown", event.unknown)?;
    value.set_item("arguments_hmac", hex_digest(&event.arguments_hmac))?;
    value.set_item("hmac_key_id", &event.hmac_key_id)?;
    value.set_item(
        "retry_decision",
        event.retry_decision.map(|decision| decision.as_db_str()),
    )?;
    value.set_item("reason_code", event.reason_code)?;
    value.set_item("output_withheld", event.output_withheld)?;
    value.set_item("withheld_reason", event.withheld_reason)?;
    value.set_item("protocol_version", &event.protocol_version)?;
    Ok(value)
}

fn hex_digest(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn outcome_to_py(py: Python<'_>, outcome: BeginOutcome) -> PyResult<Py<PyAny>> {
    match outcome {
        BeginOutcome::Permit(permit) => Py::new(
            py,
            NativePermit {
                inner: Arc::new(*permit),
            },
        )
        .map(Py::into_any),
        BeginOutcome::Result(result) => {
            Py::new(py, NativeResult { inner: *result }).map(Py::into_any)
        }
    }
}

fn preflight_to_py(py: Python<'_>, outcome: PreflightOutcome) -> PyResult<Py<PyAny>> {
    match outcome {
        PreflightOutcome::Ready(preflight) => Py::new(
            py,
            NativePreflight {
                inner: Arc::new(*preflight),
            },
        )
        .map(Py::into_any),
        PreflightOutcome::Result(result) => {
            Py::new(py, NativeResult { inner: *result }).map(Py::into_any)
        }
    }
}

#[pyclass(name = "NativeRuntime", module = "dispatchguard._native")]
struct NativeRuntime {
    inner: Arc<Runtime>,
    policy_pool: Arc<PolicyWorkerPool>,
    #[cfg(feature = "fault-injection")]
    pause_marker: Arc<AtomicUsize>,
}

#[pymethods]
impl NativeRuntime {
    #[new]
    #[pyo3(signature = (journal_path, key_id, key_path, allowed_resolvers, approval_ttl_secs=300, global_active_limit=16, per_tool_active_limit=4))]
    #[allow(clippy::too_many_arguments)]
    fn new(
        py: Python<'_>,
        journal_path: String,
        key_id: String,
        key_path: String,
        allowed_resolvers: Vec<String>,
        approval_ttl_secs: u64,
        global_active_limit: usize,
        per_tool_active_limit: usize,
    ) -> PyResult<Self> {
        let path = PathBuf::from(journal_path);
        let key_path = PathBuf::from(key_path);
        let allowed_resolvers = allowed_resolvers.into_iter().collect::<HashSet<_>>();
        let inner = catch_before(py, move || {
            let mut runtime =
                Runtime::open_from_key_file(&path, key_id, &key_path, allowed_resolvers)?;
            runtime.set_approval_ttl_secs(approval_ttl_secs)?;
            runtime.set_admission_limits(global_active_limit, per_tool_active_limit)?;
            Ok(runtime)
        })?;
        Ok(Self {
            inner: Arc::new(inner),
            policy_pool: Arc::new(PolicyWorkerPool::default()),
            #[cfg(feature = "fault-injection")]
            pause_marker: Arc::new(AtomicUsize::new(0)),
        })
    }

    #[pyo3(signature = (contract, allowed_principals, policy_callback=None, policy_version=None, allowed_approvers=None, policy_timeout_ms=250, policy_workers=4))]
    #[allow(clippy::too_many_arguments)]
    fn register(
        &self,
        py: Python<'_>,
        contract: &Bound<'_, PyBytes>,
        allowed_principals: Vec<String>,
        policy_callback: Option<Py<PyAny>>,
        policy_version: Option<String>,
        allowed_approvers: Option<Vec<(String, Vec<String>)>>,
        policy_timeout_ms: u64,
        policy_workers: usize,
    ) -> PyResult<(String, String, String)> {
        let contract = contract.as_bytes().to_vec();
        let runtime = Arc::clone(&self.inner);
        let policy_pool = Arc::clone(&self.policy_pool);
        catch_before(py, move || {
            let registration = make_registration(
                contract,
                SourceType::PythonCallable,
                allowed_principals,
                policy_callback,
                policy_version,
                allowed_approvers,
                policy_timeout_ms,
                policy_workers,
                policy_pool,
            )?;
            runtime.register(registration).map(hashes_to_hex)
        })
    }

    #[pyo3(signature = (contract, allowed_principals, allowed_headers, policy_callback=None, policy_version=None, allowed_approvers=None, policy_timeout_ms=250, policy_workers=4))]
    #[allow(clippy::too_many_arguments)]
    fn register_mcp_contract(
        &self,
        py: Python<'_>,
        contract: &Bound<'_, PyBytes>,
        allowed_principals: Vec<String>,
        allowed_headers: Vec<(String, String)>,
        policy_callback: Option<Py<PyAny>>,
        policy_version: Option<String>,
        allowed_approvers: Option<Vec<(String, Vec<String>)>>,
        policy_timeout_ms: u64,
        policy_workers: usize,
    ) -> PyResult<(String, String, String)> {
        let contract = contract.as_bytes().to_vec();
        let runtime = Arc::clone(&self.inner);
        let policy_pool = Arc::clone(&self.policy_pool);
        catch_before(py, move || {
            let registration = make_registration(
                contract,
                SourceType::Mcp,
                allowed_principals,
                policy_callback,
                policy_version,
                allowed_approvers,
                policy_timeout_ms,
                policy_workers,
                policy_pool,
            )?;
            runtime
                .register_mcp(registration, &allowed_headers.into_iter().collect())
                .map(hashes_to_hex)
        })
    }

    #[pyo3(signature = (contract, allowed_principals, allowed_headers, policy_callback=None, policy_version=None, allowed_approvers=None, policy_timeout_ms=250, policy_workers=4))]
    #[allow(clippy::too_many_arguments)]
    fn replace_mcp_contract(
        &self,
        py: Python<'_>,
        contract: &Bound<'_, PyBytes>,
        allowed_principals: Vec<String>,
        allowed_headers: Vec<(String, String)>,
        policy_callback: Option<Py<PyAny>>,
        policy_version: Option<String>,
        allowed_approvers: Option<Vec<(String, Vec<String>)>>,
        policy_timeout_ms: u64,
        policy_workers: usize,
    ) -> PyResult<(String, String, String)> {
        let contract = contract.as_bytes().to_vec();
        let runtime = Arc::clone(&self.inner);
        let policy_pool = Arc::clone(&self.policy_pool);
        catch_before(py, move || {
            let registration = make_registration(
                contract,
                SourceType::Mcp,
                allowed_principals,
                policy_callback,
                policy_version,
                allowed_approvers,
                policy_timeout_ms,
                policy_workers,
                policy_pool,
            )?;
            runtime
                .replace_mcp(registration, &allowed_headers.into_iter().collect())
                .map(hashes_to_hex)
        })
    }

    fn make_mcp_contract<'py>(
        &self,
        py: Python<'py>,
        definition: &Bound<'_, PyBytes>,
        trusted_config: &Bound<'_, PyBytes>,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let definition = definition.as_bytes().to_vec();
        let trusted_config = trusted_config.as_bytes().to_vec();
        let encoded = catch_before(py, move || {
            let definition = parse_bounded_json(&definition, MAX_SCHEMA_BYTES, MAX_JSON_DEPTH)
                .map_err(|_| RuntimeError::InvalidContract)?;
            let trusted_config =
                parse_bounded_json(&trusted_config, MAX_SCHEMA_BYTES, MAX_JSON_DEPTH)
                    .map_err(|_| RuntimeError::InvalidContract)?;
            let definition: McpToolDefinition =
                serde_json::from_value(definition).map_err(|_| RuntimeError::InvalidContract)?;
            let trusted: TrustedMcpContractConfig = serde_json::from_value(trusted_config)
                .map_err(|_| RuntimeError::InvalidContract)?;
            ToolContract::from_mcp_discovery(definition, &trusted)
                .and_then(|contract| contract.to_json())
                .map_err(|_| RuntimeError::InvalidContract)
        })?;
        Ok(PyBytes::new(py, &encoded))
    }

    #[allow(clippy::too_many_arguments)]
    fn configure_mcp_review(
        &self,
        py: Python<'_>,
        tenant_id: String,
        tool_id: String,
        reviewers: Vec<String>,
        structural_policy: &str,
        semantic_policy: &str,
        development_profile: bool,
    ) -> PyResult<()> {
        let policies = DriftPolicies {
            structural: parse_drift_policy(structural_policy)
                .map_err(|error| map_error(py, error))?,
            semantic: parse_drift_policy(semantic_policy).map_err(|error| map_error(py, error))?,
        };
        let runtime = Arc::clone(&self.inner);
        catch_before(py, move || {
            runtime.configure_mcp_review(
                &TenantId(tenant_id),
                &ToolId(tool_id),
                reviewers.into_iter().collect(),
                policies,
                development_profile,
            )
        })
    }

    fn observe_mcp_contract(
        &self,
        py: Python<'_>,
        tenant_id: String,
        tool_id: String,
        pin: (String, String, String, String),
    ) -> PyResult<()> {
        let pin = parse_pin(pin).map_err(|error| map_error(py, error))?;
        let runtime = Arc::clone(&self.inner);
        catch_before(py, move || {
            runtime.observe_mcp_contract(&TenantId(tenant_id), &ToolId(tool_id), pin)
        })
    }

    fn set_mcp_protocol_version(
        &self,
        py: Python<'_>,
        tenant_id: String,
        tool_id: String,
        version: String,
    ) -> PyResult<()> {
        let runtime = Arc::clone(&self.inner);
        catch_before(py, move || {
            runtime.set_mcp_protocol_version(&TenantId(tenant_id), &ToolId(tool_id), &version)
        })
    }

    fn diff_mcp_contract(
        &self,
        py: Python<'_>,
        tenant_id: String,
        tool_id: String,
    ) -> PyResult<Option<DriftTuple>> {
        let runtime = Arc::clone(&self.inner);
        let diff = catch_before(py, move || {
            runtime.diff_mcp_contract(&TenantId(tenant_id), &ToolId(tool_id))
        })?;
        Ok(diff.map(|value| {
            (
                value.structural_changed,
                value.semantic_changed,
                value.local_changed,
                value.version_changed,
                drift_decision_name(value.decision),
                pin_to_tuple(value.pinned),
                pin_to_tuple(value.observed),
            )
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn review_mcp_contract(
        &self,
        py: Python<'_>,
        tenant_id: String,
        tool_id: String,
        reviewer_id: String,
        expected: Option<(String, String, String, String)>,
        observed: (String, String, String, String),
    ) -> PyResult<bool> {
        let expected = expected
            .map(parse_pin)
            .transpose()
            .map_err(|error| map_error(py, error))?;
        let observed = parse_pin(observed).map_err(|error| map_error(py, error))?;
        let runtime = Arc::clone(&self.inner);
        catch_before(py, move || {
            runtime.review_mcp_contract(
                &TenantId(tenant_id),
                &ToolId(tool_id),
                &reviewer_id,
                expected.as_ref(),
                &observed,
            )
        })
    }

    fn drain_audit(
        &self,
        py: Python<'_>,
        tenant_id: String,
        limit: usize,
    ) -> PyResult<Vec<(String, Py<PyBytes>)>> {
        let runtime = Arc::clone(&self.inner);
        let events = catch_before(py, move || runtime.drain_audit(&TenantId(tenant_id), limit))?;
        Ok(events
            .into_iter()
            .map(|event| {
                (
                    event.event_id.to_string(),
                    PyBytes::new(py, &event.redacted_jcs).unbind(),
                )
            })
            .collect())
    }

    fn ack_audit(
        &self,
        py: Python<'_>,
        tenant_id: String,
        event_ids: Vec<String>,
    ) -> PyResult<usize> {
        let ids = event_ids
            .into_iter()
            .map(|value| uuid::Uuid::parse_str(&value).map_err(|_| RuntimeError::InvalidInvocation))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| map_error(py, error))?;
        let runtime = Arc::clone(&self.inner);
        catch_before(py, move || runtime.ack_audit(&TenantId(tenant_id), &ids))
    }

    fn audit_health(&self, py: Python<'_>) -> PyResult<(u64, u64, u64, bool)> {
        let runtime = Arc::clone(&self.inner);
        let health = catch_before(py, move || runtime.audit_health())?;
        Ok((
            health.pending_events,
            health.pending_encrypted_bytes,
            health.capacity_bytes,
            health.delivery_degraded,
        ))
    }

    fn validate(&self, py: Python<'_>, arguments: &Bound<'_, PyBytes>) -> PyResult<()> {
        let arguments = arguments.as_bytes().to_vec();
        catch_before(py, move || {
            parse_strict_json(&arguments)
                .map(|_| ())
                .map_err(|_| RuntimeError::InvalidInvocation)
        })
    }

    fn validate_framework_json(
        &self,
        py: Python<'_>,
        arguments: &Bound<'_, PyBytes>,
    ) -> PyResult<()> {
        let arguments = arguments.as_bytes().to_vec();
        catch_before(py, move || {
            validate_framework_json(&arguments).map_err(|_| RuntimeError::InvalidInvocation)
        })
    }

    fn registered_tool_definition(
        &self,
        py: Python<'_>,
        tool_id: String,
    ) -> PyResult<(String, String, Option<String>, Vec<u8>)> {
        let runtime = Arc::clone(&self.inner);
        catch_before(py, move || {
            let definition = runtime.registered_tool_definition(&ToolId(tool_id))?;
            let schema = serde_json::to_vec(&definition.input_schema)
                .map_err(|_| RuntimeError::Unavailable)?;
            Ok((
                definition.tool_id.0,
                definition.name,
                definition.description,
                schema,
            ))
        })
    }

    fn contract_limits(
        &self,
        py: Python<'_>,
        tool_id: String,
    ) -> PyResult<(Option<u64>, Option<u64>)> {
        let runtime = Arc::clone(&self.inner);
        catch_before(py, move || runtime.contract_limits(&ToolId(tool_id)))
    }

    fn admit(&self, py: Python<'_>, preflight: &NativePreflight) -> PyResult<Option<NativeLease>> {
        let runtime = Arc::clone(&self.inner);
        let preflight = Arc::clone(&preflight.inner);
        match catch_before(py, move || {
            runtime.acquire_lease(preflight.invocation_id(), preflight.tool_id())
        }) {
            Ok(lease) => Ok(Some(NativeLease { inner: lease })),
            Err(error)
                if error
                    .value(py)
                    .getattr("code")
                    .ok()
                    .and_then(|code| code.extract::<String>().ok())
                    .as_deref()
                    == Some("OVERLOADED") =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn stop_preflight(
        &self,
        py: Python<'_>,
        preflight: &NativePreflight,
        reason: &str,
    ) -> PyResult<NativeResult> {
        let stop =
            parse_stop(reason).ok_or_else(|| map_error(py, RuntimeError::InvalidInvocation))?;
        let runtime = Arc::clone(&self.inner);
        let preflight = Arc::clone(&preflight.inner);
        catch_before(py, move || {
            runtime
                .stop_preflight(&preflight, stop)
                .map(|inner| NativeResult { inner })
        })
    }

    fn stop_early(
        &self,
        py: Python<'_>,
        tool_id: String,
        principal_id: String,
        agent_id: String,
        tenant_id: String,
        reason: &str,
    ) -> PyResult<NativeResult> {
        let stop =
            parse_stop(reason).ok_or_else(|| map_error(py, RuntimeError::InvalidInvocation))?;
        let runtime = Arc::clone(&self.inner);
        catch_before(py, move || {
            runtime
                .stop_pre_dispatch(
                    None,
                    &ToolId(tool_id),
                    None,
                    &InvocationContext {
                        principal_id,
                        agent_id,
                        tenant_id: TenantId(tenant_id),
                        metadata: serde_json::Value::Null,
                        intent_id: None,
                        session_id: None,
                        correlation_id: None,
                    },
                    stop,
                )
                .map(|inner| NativeResult { inner })
        })
    }

    fn validate_tool(
        &self,
        py: Python<'_>,
        tool_id: String,
        arguments: &Bound<'_, PyBytes>,
        principal_id: String,
        agent_id: String,
        tenant_id: String,
    ) -> PyResult<Option<NativeResult>> {
        let runtime = Arc::clone(&self.inner);
        let arguments = arguments.as_bytes().to_vec();
        catch_before(py, move || {
            let tool_id = ToolId(tool_id);
            match runtime.validate_for_tool(&tool_id, &arguments) {
                Ok(_) => Ok(None),
                Err(RuntimeError::InvalidInvocation) => {
                    let context = InvocationContext {
                        principal_id,
                        agent_id,
                        tenant_id: TenantId(tenant_id),
                        metadata: serde_json::Value::Null,
                        intent_id: None,
                        session_id: None,
                        correlation_id: None,
                    };
                    runtime
                        .reject_invalid(&tool_id, Some(&arguments), &context)
                        .map(|inner| Some(NativeResult { inner }))
                }
                Err(error) => Err(error),
            }
        })
    }

    fn reject_invalid(
        &self,
        py: Python<'_>,
        tool_id: String,
        principal_id: String,
        agent_id: String,
        tenant_id: String,
    ) -> PyResult<NativeResult> {
        let runtime = Arc::clone(&self.inner);
        catch_before(py, move || {
            let context = InvocationContext {
                principal_id,
                agent_id,
                tenant_id: TenantId(tenant_id),
                metadata: serde_json::Value::Null,
                intent_id: None,
                session_id: None,
                correlation_id: None,
            };
            runtime
                .reject_invalid(&ToolId(tool_id), None, &context)
                .map(|inner| NativeResult { inner })
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn begin(
        &self,
        py: Python<'_>,
        tool_id: String,
        arguments: &Bound<'_, PyBytes>,
        scope_key: String,
        principal_id: String,
        agent_id: String,
        tenant_id: String,
    ) -> PyResult<NativePermit> {
        let runtime = Arc::clone(&self.inner);
        let invocation_id = Runtime::new_invocation_id();
        let panic_id = invocation_id.clone();
        let arguments = arguments.as_bytes().to_vec();
        let outcome = py.detach(move || {
            catch_unwind(AssertUnwindSafe(|| {
                runtime.begin_with_id(
                    invocation_id,
                    &ToolId(tool_id),
                    &arguments,
                    &scope_key,
                    &InvocationContext {
                        principal_id,
                        agent_id,
                        tenant_id: TenantId(tenant_id),
                        metadata: serde_json::Value::Null,
                        intent_id: None,
                        session_id: None,
                        correlation_id: None,
                    },
                )
            }))
        });
        let permit = match outcome {
            Ok(Ok(permit)) => permit,
            Ok(Err(error)) => return Err(map_error(py, error)),
            Err(_) => {
                let runtime = Arc::clone(&self.inner);
                let classification = py.detach(move || runtime.classify_begin_panic(&panic_id));
                return Err(map_error(py, classification));
            }
        };
        Ok(NativePermit {
            inner: Arc::new(permit),
        })
    }

    #[pyo3(signature = (tool_id, arguments, scope_key, principal_id, agent_id, tenant_id, metadata=None))]
    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &self,
        py: Python<'_>,
        tool_id: String,
        arguments: &Bound<'_, PyBytes>,
        scope_key: String,
        principal_id: String,
        agent_id: String,
        tenant_id: String,
        metadata: Option<&Bound<'_, PyBytes>>,
    ) -> PyResult<Py<PyAny>> {
        let runtime = Arc::clone(&self.inner);
        let invocation_id = Runtime::new_invocation_id();
        let panic_id = invocation_id.clone();
        let arguments = arguments.as_bytes().to_vec();
        let metadata = metadata.map_or_else(|| b"null".to_vec(), |value| value.as_bytes().to_vec());
        let outcome = py.detach(move || {
            catch_unwind(AssertUnwindSafe(|| {
                let metadata = parse_bounded_json(&metadata, MAX_POLICY_METADATA_BYTES, 64)
                    .map_err(|_| RuntimeError::InvalidInvocation)?;
                runtime.prepare_with_id(
                    invocation_id,
                    &ToolId(tool_id),
                    &arguments,
                    &scope_key,
                    &InvocationContext {
                        principal_id,
                        agent_id,
                        tenant_id: TenantId(tenant_id),
                        metadata,
                        intent_id: None,
                        session_id: None,
                        correlation_id: None,
                    },
                )
            }))
        });
        let decision = match outcome {
            Ok(Ok(decision)) => decision,
            Ok(Err(error)) => return Err(map_error(py, error)),
            Err(_) => {
                let runtime = Arc::clone(&self.inner);
                let classification = py.detach(move || runtime.classify_begin_panic(&panic_id));
                return Err(map_error(py, classification));
            }
        };
        outcome_to_py(py, decision)
    }

    /// Read-only test-build timing path; never returns a permit.
    #[cfg(feature = "benchmark-probe")]
    #[pyo3(signature = (tool_id, arguments, scope_key, principal_id, agent_id, tenant_id))]
    #[allow(clippy::too_many_arguments)]
    fn benchmark_local_checks(
        &self,
        py: Python<'_>,
        tool_id: String,
        arguments: &Bound<'_, PyBytes>,
        scope_key: String,
        principal_id: String,
        agent_id: String,
        tenant_id: String,
    ) -> PyResult<(u64, u64, u64, u64, u64)> {
        let runtime = Arc::clone(&self.inner);
        let arguments = arguments.as_bytes().to_vec();
        let timings = catch_before(py, move || {
            runtime.benchmark_local_checks(
                &ToolId(tool_id),
                &arguments,
                &scope_key,
                &InvocationContext {
                    principal_id,
                    agent_id,
                    tenant_id: TenantId(tenant_id),
                    metadata: serde_json::Value::Null,
                    intent_id: None,
                    session_id: None,
                    correlation_id: None,
                },
            )
        })?;
        Ok((
            timings.validation_ns,
            timings.drift_ns,
            timings.guard_ns,
            timings.policy_ns,
            timings.combined_ns,
        ))
    }

    #[pyo3(signature = (tool_id, arguments, scope_key, principal_id, agent_id, tenant_id, metadata=None, intent_id=None, session_id=None, correlation_id=None))]
    #[allow(clippy::too_many_arguments)]
    fn preflight(
        &self,
        py: Python<'_>,
        tool_id: String,
        arguments: &Bound<'_, PyBytes>,
        scope_key: String,
        principal_id: String,
        agent_id: String,
        tenant_id: String,
        metadata: Option<&Bound<'_, PyBytes>>,
        intent_id: Option<String>,
        session_id: Option<String>,
        correlation_id: Option<String>,
    ) -> PyResult<Py<PyAny>> {
        let runtime = Arc::clone(&self.inner);
        let arguments = arguments.as_bytes().to_vec();
        let metadata = metadata.map_or_else(|| b"null".to_vec(), |value| value.as_bytes().to_vec());
        let outcome = catch_before(py, move || {
            let metadata = parse_bounded_json(&metadata, MAX_POLICY_METADATA_BYTES, 64)
                .map_err(|_| RuntimeError::InvalidInvocation)?;
            runtime.preflight(
                &ToolId(tool_id),
                &arguments,
                &scope_key,
                &InvocationContext {
                    principal_id,
                    agent_id,
                    tenant_id: TenantId(tenant_id),
                    metadata,
                    intent_id,
                    session_id,
                    correlation_id,
                },
            )
        })?;
        preflight_to_py(py, outcome)
    }

    #[pyo3(signature = (invocation_id, token, arguments, scope_key, principal_id, agent_id, tenant_id, metadata=None, intent_id=None, session_id=None, correlation_id=None))]
    #[allow(clippy::too_many_arguments)]
    fn preflight_resume(
        &self,
        py: Python<'_>,
        invocation_id: String,
        token: String,
        arguments: &Bound<'_, PyBytes>,
        scope_key: String,
        principal_id: String,
        agent_id: String,
        tenant_id: String,
        metadata: Option<&Bound<'_, PyBytes>>,
        intent_id: Option<String>,
        session_id: Option<String>,
        correlation_id: Option<String>,
    ) -> PyResult<Py<PyAny>> {
        let runtime = Arc::clone(&self.inner);
        let arguments = arguments.as_bytes().to_vec();
        let metadata = metadata.map_or_else(|| b"null".to_vec(), |value| value.as_bytes().to_vec());
        let outcome = catch_before(py, move || {
            let metadata = parse_bounded_json(&metadata, MAX_POLICY_METADATA_BYTES, 64)
                .map_err(|_| RuntimeError::InvalidInvocation)?;
            runtime.preflight_resume(
                &dispatchguard_core::state::InvocationId(invocation_id),
                &token,
                &arguments,
                &scope_key,
                &InvocationContext {
                    principal_id,
                    agent_id,
                    tenant_id: TenantId(tenant_id),
                    metadata,
                    intent_id,
                    session_id,
                    correlation_id,
                },
            )
        })?;
        preflight_to_py(py, outcome)
    }

    #[pyo3(signature = (preflight, lease, arguments, scope_key, principal_id, agent_id, tenant_id, remaining_ms, metadata=None, token=None, intent_id=None, session_id=None, correlation_id=None))]
    #[allow(clippy::too_many_arguments)]
    fn finish_preflight(
        &self,
        py: Python<'_>,
        preflight: &NativePreflight,
        lease: &NativeLease,
        arguments: &Bound<'_, PyBytes>,
        scope_key: String,
        principal_id: String,
        agent_id: String,
        tenant_id: String,
        remaining_ms: u64,
        metadata: Option<&Bound<'_, PyBytes>>,
        token: Option<String>,
        intent_id: Option<String>,
        session_id: Option<String>,
        correlation_id: Option<String>,
    ) -> PyResult<Py<PyAny>> {
        let runtime = Arc::clone(&self.inner);
        let preflight = Arc::clone(&preflight.inner);
        let lease = lease.inner.clone();
        let arguments = arguments.as_bytes().to_vec();
        let metadata = metadata.map_or_else(|| b"null".to_vec(), |value| value.as_bytes().to_vec());
        let panic_id = preflight.invocation_id().clone();
        let outcome = py.detach(move || {
            catch_unwind(AssertUnwindSafe(|| {
                let metadata = parse_bounded_json(&metadata, MAX_POLICY_METADATA_BYTES, 64)
                    .map_err(|_| RuntimeError::InvalidInvocation)?;
                let context = InvocationContext {
                    principal_id,
                    agent_id,
                    tenant_id: TenantId(tenant_id),
                    metadata,
                    intent_id,
                    session_id,
                    correlation_id,
                };
                match token {
                    Some(token) => runtime.finish_resume(
                        &preflight,
                        &lease,
                        &token,
                        &arguments,
                        &scope_key,
                        &context,
                        Duration::from_millis(remaining_ms),
                    ),
                    None => runtime.finish_preflight(
                        &preflight,
                        &lease,
                        &arguments,
                        &scope_key,
                        &context,
                        Duration::from_millis(remaining_ms),
                    ),
                }
            }))
        });
        let outcome = match outcome {
            Ok(Ok(value)) => value,
            Ok(Err(error)) => return Err(map_error(py, error)),
            Err(_) => {
                let runtime = Arc::clone(&self.inner);
                let classification = py.detach(move || runtime.classify_begin_panic(&panic_id));
                return Err(map_error(py, classification));
            }
        };
        outcome_to_py(py, outcome)
    }

    fn issue_approval(
        &self,
        py: Python<'_>,
        invocation_id: String,
        approver_id: String,
        tenant_id: String,
    ) -> PyResult<String> {
        let runtime = Arc::clone(&self.inner);
        catch_before(py, move || {
            runtime.issue_approval(
                &dispatchguard_core::state::InvocationId(invocation_id),
                &InvocationContext {
                    principal_id: approver_id,
                    agent_id: "approver".to_owned(),
                    tenant_id: TenantId(tenant_id),
                    metadata: serde_json::Value::Null,
                    intent_id: None,
                    session_id: None,
                    correlation_id: None,
                },
            )
        })
    }

    #[pyo3(signature = (invocation_id, token, arguments, scope_key, principal_id, agent_id, tenant_id, metadata=None))]
    #[allow(clippy::too_many_arguments)]
    fn resume(
        &self,
        py: Python<'_>,
        invocation_id: String,
        token: String,
        arguments: &Bound<'_, PyBytes>,
        scope_key: String,
        principal_id: String,
        agent_id: String,
        tenant_id: String,
        metadata: Option<&Bound<'_, PyBytes>>,
    ) -> PyResult<Py<PyAny>> {
        let runtime = Arc::clone(&self.inner);
        let arguments = arguments.as_bytes().to_vec();
        let metadata = metadata.map_or_else(|| b"null".to_vec(), |value| value.as_bytes().to_vec());
        let panic_id = dispatchguard_core::state::InvocationId(invocation_id);
        let checked_id = panic_id.clone();
        let outcome = py.detach(move || {
            catch_unwind(AssertUnwindSafe(|| {
                let metadata = parse_bounded_json(&metadata, MAX_POLICY_METADATA_BYTES, 64)
                    .map_err(|_| RuntimeError::InvalidInvocation)?;
                runtime.resume(
                    &checked_id,
                    &token,
                    &arguments,
                    &scope_key,
                    &InvocationContext {
                        principal_id,
                        agent_id,
                        tenant_id: TenantId(tenant_id),
                        metadata,
                        intent_id: None,
                        session_id: None,
                        correlation_id: None,
                    },
                )
            }))
        });
        let decision = match outcome {
            Ok(Ok(decision)) => decision,
            Ok(Err(error)) => return Err(map_error(py, error)),
            Err(_) => {
                let runtime = Arc::clone(&self.inner);
                let classification = py.detach(move || runtime.classify_begin_panic(&panic_id));
                return Err(map_error(py, classification));
            }
        };
        outcome_to_py(py, decision)
    }

    fn consume(&self, py: Python<'_>, permit: &NativePermit) -> PyResult<()> {
        let runtime = Arc::clone(&self.inner);
        let permit = Arc::clone(&permit.inner);
        match py.detach(move || catch_unwind(AssertUnwindSafe(|| runtime.consume_permit(&permit))))
        {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(map_error(py, error)),
            Err(_) => Err(map_error(py, self.inner.classify_after_dispatch_panic())),
        }
    }

    #[pyo3(signature = (permit, state, withheld_reason=None))]
    fn finalize(
        &self,
        py: Python<'_>,
        permit: &NativePermit,
        state: &str,
        withheld_reason: Option<&str>,
    ) -> PyResult<NativeResult> {
        let state =
            parse_state(state).ok_or_else(|| map_error(py, RuntimeError::InvalidInvocation))?;
        let withholding = withheld_reason
            .map(|reason| parse_withholding(reason).ok_or(RuntimeError::InvalidInvocation))
            .transpose()
            .map_err(|error| map_error(py, error))?;
        let runtime = Arc::clone(&self.inner);
        let permit = Arc::clone(&permit.inner);
        match py.detach(move || {
            catch_unwind(AssertUnwindSafe(|| {
                runtime.finalize_with_output(&permit, state, withholding)
            }))
        }) {
            Ok(Ok(result)) => Ok(NativeResult { inner: result }),
            Ok(Err(error)) => Err(map_error(py, error)),
            Err(_) => Err(map_error(py, self.inner.classify_after_dispatch_panic())),
        }
    }

    #[pyo3(signature = (permit, evidence, http_status=None, protocol_code=None, model_output_withheld=false, withheld_reason=None))]
    #[allow(clippy::too_many_arguments)]
    fn finalize_mcp(
        &self,
        py: Python<'_>,
        permit: &NativePermit,
        evidence: &str,
        http_status: Option<u16>,
        protocol_code: Option<i32>,
        model_output_withheld: bool,
        withheld_reason: Option<&str>,
    ) -> PyResult<NativeResult> {
        let evidence = parse_mcp_evidence(evidence, http_status, protocol_code)
            .map_err(|error| map_error(py, error))?;
        let withholding = match withheld_reason {
            Some(value) => Some(
                parse_withholding(value)
                    .ok_or_else(|| map_error(py, RuntimeError::InvalidInvocation))?,
            ),
            None if model_output_withheld => Some(OutputWithholding::TooLarge),
            None => None,
        };
        let runtime = Arc::clone(&self.inner);
        let permit = Arc::clone(&permit.inner);
        match py.detach(move || {
            catch_unwind(AssertUnwindSafe(|| {
                runtime.finalize_mcp_with_output(&permit, evidence, withholding)
            }))
        }) {
            Ok(Ok(result)) => Ok(NativeResult { inner: result }),
            Ok(Err(error)) => Err(map_error(py, error)),
            Err(_) => Err(map_error(py, self.inner.classify_after_dispatch_panic())),
        }
    }

    fn mcp_delivery_key(&self, py: Python<'_>, permit: &NativePermit) -> PyResult<Option<String>> {
        let runtime = Arc::clone(&self.inner);
        let permit = Arc::clone(&permit.inner);
        catch_before(py, move || runtime.mcp_delivery_key(&permit))
    }

    #[pyo3(signature = (previous, arguments, scope_key, principal_id, agent_id, tenant_id, metadata=None, intent_id=None, session_id=None, correlation_id=None))]
    #[allow(clippy::too_many_arguments)]
    fn authorize_mcp_retry(
        &self,
        py: Python<'_>,
        previous: &NativePermit,
        arguments: &Bound<'_, PyBytes>,
        scope_key: String,
        principal_id: String,
        agent_id: String,
        tenant_id: String,
        metadata: Option<&Bound<'_, PyBytes>>,
        intent_id: Option<String>,
        session_id: Option<String>,
        correlation_id: Option<String>,
    ) -> PyResult<NativePermit> {
        let runtime = Arc::clone(&self.inner);
        let previous = Arc::clone(&previous.inner);
        let invocation_id = previous.invocation_id().clone();
        let arguments = arguments.as_bytes().to_vec();
        let metadata = metadata.map_or_else(|| b"null".to_vec(), |value| value.as_bytes().to_vec());
        let outcome = py.detach(move || {
            catch_unwind(AssertUnwindSafe(|| {
                let metadata = parse_bounded_json(&metadata, MAX_POLICY_METADATA_BYTES, 64)
                    .map_err(|_| RuntimeError::InvalidInvocation)?;
                runtime.authorize_mcp_retry(
                    &previous,
                    &arguments,
                    &scope_key,
                    &InvocationContext {
                        principal_id,
                        agent_id,
                        tenant_id: TenantId(tenant_id),
                        metadata,
                        intent_id,
                        session_id,
                        correlation_id,
                    },
                )
            }))
        });
        match outcome {
            Ok(Ok(permit)) => Ok(NativePermit {
                inner: Arc::new(permit),
            }),
            Ok(Err(error)) => Err(map_error(py, error)),
            Err(_) => {
                let runtime = Arc::clone(&self.inner);
                let classification =
                    py.detach(move || runtime.classify_begin_panic(&invocation_id));
                Err(map_error(py, classification))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve(
        &self,
        py: Python<'_>,
        record_id: i64,
        outcome: &str,
        actor_id: String,
        agent_id: String,
        tenant_id: String,
    ) -> PyResult<()> {
        let outcome = parse_resolution(outcome)
            .ok_or_else(|| map_error(py, RuntimeError::InvalidInvocation))?;
        let runtime = Arc::clone(&self.inner);
        catch_before(py, move || {
            runtime.resolve(
                record_id,
                outcome,
                &InvocationContext {
                    principal_id: actor_id,
                    agent_id,
                    tenant_id: TenantId(tenant_id),
                    metadata: serde_json::Value::Null,
                    intent_id: None,
                    session_id: None,
                    correlation_id: None,
                },
            )
        })
    }

    #[cfg(feature = "fault-injection")]
    fn inject_expire_pending_approval(
        &self,
        py: Python<'_>,
        invocation_id: String,
    ) -> PyResult<()> {
        let runtime = Arc::clone(&self.inner);
        catch_before(py, move || {
            runtime.inject_expire_pending_approval(&dispatchguard_core::state::InvocationId(
                invocation_id,
            ))
        })
    }

    #[cfg(feature = "fault-injection")]
    fn inject_panic_before(&self, py: Python<'_>) -> PyResult<()> {
        catch_before(py, || -> Result<(), RuntimeError> {
            panic!("injected before dispatch")
        })
    }

    #[cfg(feature = "fault-injection")]
    fn inject_pause_audit_health(&self, py: Python<'_>, milliseconds: u64) -> PyResult<()> {
        let runtime = Arc::clone(&self.inner);
        let marker = Arc::clone(&self.pause_marker);
        catch_before(py, move || {
            marker.store(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(milliseconds.min(2_000)));
            let _ = runtime.audit_health()?;
            marker.store(2, Ordering::SeqCst);
            Ok(())
        })
    }

    #[cfg(feature = "fault-injection")]
    fn inject_pause_marker(&self) -> usize {
        self.pause_marker.load(Ordering::SeqCst)
    }

    #[cfg(feature = "fault-injection")]
    fn inject_pause_mcp_review(
        &self,
        py: Python<'_>,
        tenant_id: String,
        tool_id: String,
        reviewer_id: String,
        observed: (String, String, String, String),
        milliseconds: u64,
    ) -> PyResult<bool> {
        let pin = parse_pin(observed).map_err(|error| map_error(py, error))?;
        let runtime = Arc::clone(&self.inner);
        let marker = Arc::clone(&self.pause_marker);
        catch_before(py, move || {
            marker.store(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(milliseconds.min(2_000)));
            let reviewed = runtime.review_mcp_contract(
                &TenantId(tenant_id),
                &ToolId(tool_id),
                &reviewer_id,
                None,
                &pin,
            )?;
            marker.store(2, Ordering::SeqCst);
            Ok(reviewed)
        })
    }

    #[cfg(feature = "fault-injection")]
    fn inject_panic_registration(
        &self,
        py: Python<'_>,
        contract: &Bound<'_, PyBytes>,
    ) -> PyResult<()> {
        let contract = contract.as_bytes().to_vec();
        catch_before(py, move || -> Result<(), RuntimeError> {
            let _ =
                ToolContract::from_json(&contract).map_err(|_| RuntimeError::InvalidContract)?;
            panic!("injected during registration")
        })
    }

    #[cfg(feature = "fault-injection")]
    fn inject_panic_after(&self, py: Python<'_>, permit: &NativePermit) -> PyResult<()> {
        let runtime = Arc::clone(&self.inner);
        let permit = Arc::clone(&permit.inner);
        let outcome = py.detach(move || {
            catch_unwind(AssertUnwindSafe(|| -> Result<(), RuntimeError> {
                runtime.consume_permit(&permit)?;
                panic!("injected after dispatch")
            }))
        });
        match outcome {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(error)) => Err(map_error(py, error)),
            Err(_) => Err(map_error(py, self.inner.classify_after_dispatch_panic())),
        }
    }
}

/// Test-only Python-to-Rust crossing measurement. It does not accept a runtime,
/// invoke policy, acquire a permit, or authorize dispatch.
#[cfg(feature = "benchmark-probe")]
#[pyfunction]
fn benchmark_ffi_roundtrip(value: u64) -> u64 {
    value
}

/// Test-only contract fingerprint probe; it does not register a tool.
#[cfg(feature = "benchmark-probe")]
#[pyfunction]
fn benchmark_contract_hashes(contract: &Bound<'_, PyBytes>) -> PyResult<(String, String, String)> {
    let parsed = ToolContract::from_json(contract.as_bytes())
        .map_err(|_| InvalidContractError::new_err("INVALID_CONTRACT"))?;
    let hashes = dispatchguard_core::fingerprint::compute_contract_hashes(&parsed)
        .map_err(|_| InvalidContractError::new_err("INVALID_CONTRACT"))?;
    Ok(hashes_to_hex(hashes))
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add("DispatchGuardError", py.get_type::<DispatchGuardError>())?;
    m.add(
        "InvalidInvocationError",
        py.get_type::<InvalidInvocationError>(),
    )?;
    m.add(
        "InvalidContractError",
        py.get_type::<InvalidContractError>(),
    )?;
    m.add("DuplicateToolError", py.get_type::<DuplicateToolError>())?;
    m.add("DispatchDeniedError", py.get_type::<DispatchDeniedError>())?;
    m.add(
        "JournalUnavailableError",
        py.get_type::<JournalUnavailableError>(),
    )?;
    m.add("UnknownOutcomeError", py.get_type::<UnknownOutcomeError>())?;
    m.add("InvalidPermitError", py.get_type::<InvalidPermitError>())?;
    m.add("PanicContainedError", py.get_type::<PanicContainedError>())?;
    m.add_class::<NativeRuntime>()?;
    m.add_class::<NativePermit>()?;
    m.add_class::<NativePreflight>()?;
    m.add_class::<NativeLease>()?;
    m.add_class::<NativeResult>()?;
    #[cfg(feature = "benchmark-probe")]
    m.add_function(wrap_pyfunction!(benchmark_ffi_roundtrip, m)?)?;
    #[cfg(feature = "benchmark-probe")]
    m.add_function(wrap_pyfunction!(benchmark_contract_hashes, m)?)?;
    Ok(())
}
