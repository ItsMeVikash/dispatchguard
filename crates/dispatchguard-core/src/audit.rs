use std::time::SystemTime;

use uuid::Uuid;

use crate::state::{ExecutionState, InvocationId, RetryDecision, TenantId, ToolId};

/// Metadata-only event. No raw arguments, results, credentials, or scope keys.
#[derive(Debug, Clone)]
pub struct AuditEvent {
    pub event_id: Uuid,
    pub invocation_id: InvocationId,
    pub tool_id: ToolId,
    pub tenant_id: TenantId,
    pub principal_id: String,
    pub agent_id: String,
    pub state: ExecutionState,
    pub retry_decision: Option<RetryDecision>,
    pub reason_code: Option<&'static str>,
    pub output_withheld: bool,
    pub withheld_reason: Option<&'static str>,
    pub unknown: bool,
    pub arguments_hmac: Vec<u8>,
    pub hmac_key_id: String,
    pub timestamp: SystemTime,
}
