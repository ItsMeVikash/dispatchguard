use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;

use dispatchguard_core::audit::AuditEvent;
use dispatchguard_core::contract::{SourceType, ToolContract};
use dispatchguard_core::policy::{InvocationContext, ToolRegistration};
use dispatchguard_core::runtime::{DispatchPermit, ExecutionResult, Runtime, RuntimeError};
use dispatchguard_core::state::{ExecutionState, ResolutionOutcome, TenantId, ToolId};
use dispatchguard_core::strict_json::parse_strict_json;
use pyo3::create_exception;
use pyo3::exceptions::PyException;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};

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

fn parse_resolution(value: &str) -> Option<ResolutionOutcome> {
    match value {
        "APPLIED" => Some(ResolutionOutcome::Applied),
        "NOT_APPLIED" => Some(ResolutionOutcome::NotApplied),
        "ABANDONED" => Some(ResolutionOutcome::Abandoned),
        _ => None,
    }
}

#[pyclass(name = "NativePermit", module = "dispatchguard._native")]
struct NativePermit {
    inner: Arc<DispatchPermit>,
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

#[pyclass(name = "NativeRuntime", module = "dispatchguard._native")]
struct NativeRuntime {
    inner: Arc<Runtime>,
}

#[pymethods]
impl NativeRuntime {
    #[new]
    fn new(
        py: Python<'_>,
        journal_path: String,
        key_id: String,
        key_path: String,
        allowed_resolvers: Vec<String>,
    ) -> PyResult<Self> {
        let path = PathBuf::from(journal_path);
        let key_path = PathBuf::from(key_path);
        let allowed_resolvers = allowed_resolvers.into_iter().collect::<HashSet<_>>();
        let inner = catch_before(py, move || {
            Runtime::open_from_key_file(&path, key_id, &key_path, allowed_resolvers)
        })?;
        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    fn register(
        &self,
        py: Python<'_>,
        contract: &Bound<'_, PyBytes>,
        allowed_principals: Vec<String>,
    ) -> PyResult<(String, String, String)> {
        let contract = contract.as_bytes().to_vec();
        let runtime = Arc::clone(&self.inner);
        catch_before(py, move || {
            let contract =
                ToolContract::from_json(&contract).map_err(|_| RuntimeError::InvalidContract)?;
            if contract.source_type() != SourceType::PythonCallable {
                return Err(RuntimeError::InvalidContract);
            }
            let hashes = runtime.register(ToolRegistration {
                contract,
                allowed_principals: allowed_principals.into_iter().collect(),
            })?;
            Ok((
                hashes.server_structural_hash.to_hex(),
                hashes.server_semantic_hash.to_hex(),
                hashes.local_contract_hash.to_hex(),
            ))
        })
    }

    fn validate(&self, py: Python<'_>, arguments: &Bound<'_, PyBytes>) -> PyResult<()> {
        let arguments = arguments.as_bytes().to_vec();
        catch_before(py, move || {
            parse_strict_json(&arguments)
                .map(|_| ())
                .map_err(|_| RuntimeError::InvalidInvocation)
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
                Ok(()) => Ok(None),
                Err(RuntimeError::InvalidInvocation) => {
                    let context = InvocationContext {
                        principal_id,
                        agent_id,
                        tenant_id: TenantId(tenant_id),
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

    fn finalize(
        &self,
        py: Python<'_>,
        permit: &NativePermit,
        state: &str,
    ) -> PyResult<NativeResult> {
        let state =
            parse_state(state).ok_or_else(|| map_error(py, RuntimeError::InvalidInvocation))?;
        let runtime = Arc::clone(&self.inner);
        let permit = Arc::clone(&permit.inner);
        match py.detach(move || catch_unwind(AssertUnwindSafe(|| runtime.finalize(&permit, state))))
        {
            Ok(Ok(result)) => Ok(NativeResult { inner: result }),
            Ok(Err(error)) => Err(map_error(py, error)),
            Err(_) => Err(map_error(py, self.inner.classify_after_dispatch_panic())),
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
                },
            )
        })
    }

    #[cfg(feature = "fault-injection")]
    fn inject_panic_before(&self, py: Python<'_>) -> PyResult<()> {
        catch_before(py, || -> Result<(), RuntimeError> {
            panic!("injected before dispatch")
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
    m.add_class::<NativeResult>()?;
    Ok(())
}
