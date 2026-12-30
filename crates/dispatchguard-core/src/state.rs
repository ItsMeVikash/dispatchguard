use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InvocationId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ToolId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TenantId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    ReadOnly,
    Write,
    Destructive,
    Unknown,
}

impl Effect {
    #[must_use]
    pub fn is_effectful(self) -> bool {
        match self {
            Self::ReadOnly => false,
            Self::Write | Self::Destructive | Self::Unknown => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureSemantics {
    Atomic,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionOutcome {
    Applied,
    NotApplied,
    Abandoned,
}

impl ResolutionOutcome {
    #[must_use]
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Applied => "APPLIED",
            Self::NotApplied => "NOT_APPLIED",
            Self::Abandoned => "ABANDONED",
        }
    }

    #[must_use]
    pub fn as_state(self) -> ExecutionState {
        match self {
            Self::Applied => ExecutionState::ResolvedApplied,
            Self::NotApplied => ExecutionState::ResolvedNotApplied,
            Self::Abandoned => ExecutionState::ResolvedAbandoned,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryDecision {
    AllowRetry,
    DenyRetry,
    RequiresReconciliation,
    RequiresIdempotency,
}

impl RetryDecision {
    #[must_use]
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::AllowRetry => "ALLOW_RETRY",
            Self::DenyRetry => "DENY_RETRY",
            Self::RequiresReconciliation => "REQUIRES_RECONCILIATION",
            Self::RequiresIdempotency => "REQUIRES_IDEMPOTENCY",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionState {
    Created,
    Validated,
    RejectedInvalid,
    Denied,
    AwaitingApproval,
    ApprovalExpired,
    Dispatching,
    Succeeded,
    FailedPreDispatch,
    FailedReported,
    UnknownAfterDispatch,
    CancelledPreDispatch,
    CancelledAfterDispatch,
    ResolvedApplied,
    ResolvedNotApplied,
    ResolvedAbandoned,
}

/// Host-facing certainty about execution, independent of an observed error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutcomeCertainty {
    ConfirmedSuccess,
    ConfirmedNoEffect,
    ReportedFailure,
    Unknown,
}

impl OutcomeCertainty {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ConfirmedSuccess => "CONFIRMED_SUCCESS",
            Self::ConfirmedNoEffect => "CONFIRMED_NO_EFFECT",
            Self::ReportedFailure => "REPORTED_FAILURE",
            Self::Unknown => "UNKNOWN",
        }
    }

    #[must_use]
    pub fn for_state(state: ExecutionState) -> Option<Self> {
        match state {
            ExecutionState::Succeeded => Some(Self::ConfirmedSuccess),
            ExecutionState::RejectedInvalid
            | ExecutionState::Denied
            | ExecutionState::ApprovalExpired
            | ExecutionState::FailedPreDispatch
            | ExecutionState::CancelledPreDispatch => Some(Self::ConfirmedNoEffect),
            ExecutionState::FailedReported => Some(Self::ReportedFailure),
            ExecutionState::UnknownAfterDispatch | ExecutionState::CancelledAfterDispatch => {
                Some(Self::Unknown)
            }
            ExecutionState::Created
            | ExecutionState::Validated
            | ExecutionState::AwaitingApproval
            | ExecutionState::Dispatching
            | ExecutionState::ResolvedApplied
            | ExecutionState::ResolvedNotApplied
            | ExecutionState::ResolvedAbandoned => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultErrorCategory {
    InvalidInput,
    LocalExecutionError,
    Timeout,
    TransportLost,
    RemoteToolError,
    OutputUnavailable,
    InternalError,
    Other,
}

impl ResultErrorCategory {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidInput => "InvalidInput",
            Self::LocalExecutionError => "LocalExecutionError",
            Self::Timeout => "Timeout",
            Self::TransportLost => "TransportLost",
            Self::RemoteToolError => "RemoteToolError",
            Self::OutputUnavailable => "OutputUnavailable",
            Self::InternalError => "InternalError",
            Self::Other => "Other",
        }
    }
}

/// Safe, stable result metadata. The code comes only from core-owned literals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResultError {
    pub category: ResultErrorCategory,
    pub code: Option<&'static str>,
}

impl ResultError {
    #[must_use]
    pub fn classify(state: ExecutionState, code: Option<&'static str>) -> Option<Self> {
        if matches!(
            state,
            ExecutionState::Created
                | ExecutionState::Validated
                | ExecutionState::Denied
                | ExecutionState::AwaitingApproval
                | ExecutionState::ApprovalExpired
                | ExecutionState::Dispatching
                | ExecutionState::Succeeded
                | ExecutionState::CancelledPreDispatch
                | ExecutionState::CancelledAfterDispatch
                | ExecutionState::ResolvedApplied
                | ExecutionState::ResolvedNotApplied
                | ExecutionState::ResolvedAbandoned
        ) {
            return None;
        }
        let category = match code {
            Some("INVALID_INVOCATION") => ResultErrorCategory::InvalidInput,
            Some("DEADLINE_EXCEEDED" | "OUTPUT_NORMALIZATION_TIMEOUT") => {
                ResultErrorCategory::Timeout
            }
            Some("TRANSPORT_UNKNOWN" | "PROVEN_LOCAL" | "WIRE_LIMIT_INCOMPLETE") => {
                ResultErrorCategory::TransportLost
            }
            Some(
                "TOOL_REPORTED_ERROR"
                | "UNSUPPORTED_INPUT_REQUEST"
                | "SERVER_REJECTED"
                | "HTTP_5XX",
            ) => ResultErrorCategory::RemoteToolError,
            Some("OUTPUT_NOT_JSON" | "OUTPUT_TOO_LARGE") => ResultErrorCategory::OutputUnavailable,
            Some("PANIC_CONTAINED" | "FINALIZATION_UNAVAILABLE") => {
                ResultErrorCategory::InternalError
            }
            Some(_) => ResultErrorCategory::Other,
            None => match state {
                ExecutionState::FailedReported => ResultErrorCategory::LocalExecutionError,
                ExecutionState::FailedPreDispatch | ExecutionState::UnknownAfterDispatch => {
                    return None;
                }
                ExecutionState::RejectedInvalid => ResultErrorCategory::InvalidInput,
                ExecutionState::Created
                | ExecutionState::Validated
                | ExecutionState::Denied
                | ExecutionState::AwaitingApproval
                | ExecutionState::ApprovalExpired
                | ExecutionState::Dispatching
                | ExecutionState::Succeeded
                | ExecutionState::CancelledPreDispatch
                | ExecutionState::CancelledAfterDispatch
                | ExecutionState::ResolvedApplied
                | ExecutionState::ResolvedNotApplied
                | ExecutionState::ResolvedAbandoned => return None,
            },
        };
        Some(Self { category, code })
    }
}

#[cfg(test)]
mod result_contract_tests {
    use super::{ExecutionState, OutcomeCertainty, ResultError, ResultErrorCategory};

    #[test]
    fn certainty_is_exhaustive_and_independent_of_error() {
        assert_eq!(
            OutcomeCertainty::for_state(ExecutionState::Succeeded),
            Some(OutcomeCertainty::ConfirmedSuccess)
        );
        assert_eq!(
            OutcomeCertainty::for_state(ExecutionState::FailedReported),
            Some(OutcomeCertainty::ReportedFailure)
        );
        assert_eq!(
            OutcomeCertainty::for_state(ExecutionState::UnknownAfterDispatch),
            Some(OutcomeCertainty::Unknown)
        );
        assert_eq!(
            OutcomeCertainty::for_state(ExecutionState::CancelledAfterDispatch),
            Some(OutcomeCertainty::Unknown)
        );
        assert_eq!(
            OutcomeCertainty::for_state(ExecutionState::AwaitingApproval),
            None
        );
        assert_eq!(
            OutcomeCertainty::for_state(ExecutionState::RejectedInvalid),
            Some(OutcomeCertainty::ConfirmedNoEffect)
        );
        assert_eq!(
            ResultError::classify(ExecutionState::Denied, Some("UNRESOLVED_PRIOR_ACTION")),
            None
        );
        assert_eq!(
            ResultError::classify(
                ExecutionState::UnknownAfterDispatch,
                Some("DEADLINE_EXCEEDED")
            )
            .map(|error| error.category),
            Some(ResultErrorCategory::Timeout)
        );
        assert_eq!(
            ResultError::classify(ExecutionState::UnknownAfterDispatch, None),
            None
        );
        assert_eq!(
            ResultError::classify(ExecutionState::FailedReported, Some("TOOL_REPORTED_ERROR"))
                .map(|error| error.category),
            Some(ResultErrorCategory::RemoteToolError)
        );
        assert_eq!(
            ResultError::classify(ExecutionState::FailedReported, Some("FUTURE_SAFE_CODE"))
                .map(|error| error.category),
            Some(ResultErrorCategory::Other)
        );
    }
}

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
#[error("illegal execution state transition")]
pub struct IllegalTransition;

impl ExecutionState {
    #[must_use]
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Created => "CREATED",
            Self::Validated => "VALIDATED",
            Self::RejectedInvalid => "REJECTED_INVALID",
            Self::Denied => "DENIED",
            Self::AwaitingApproval => "AWAITING_APPROVAL",
            Self::ApprovalExpired => "APPROVAL_EXPIRED",
            Self::Dispatching => "DISPATCHING",
            Self::Succeeded => "SUCCEEDED",
            Self::FailedPreDispatch => "FAILED_PRE_DISPATCH",
            Self::FailedReported => "FAILED_REPORTED",
            Self::UnknownAfterDispatch => "UNKNOWN_AFTER_DISPATCH",
            Self::CancelledPreDispatch => "CANCELLED_PRE_DISPATCH",
            Self::CancelledAfterDispatch => "CANCELLED_AFTER_DISPATCH",
            Self::ResolvedApplied => "RESOLVED_APPLIED",
            Self::ResolvedNotApplied => "RESOLVED_NOT_APPLIED",
            Self::ResolvedAbandoned => "RESOLVED_ABANDONED",
        }
    }

    /// Apply the ADR-0002 walking-skeleton transition table.
    pub fn transition(self, next: Self) -> Result<Self, IllegalTransition> {
        let allowed: &[Self] = match self {
            Self::Created => &[
                Self::Validated,
                Self::RejectedInvalid,
                Self::FailedPreDispatch,
                Self::CancelledPreDispatch,
            ],
            Self::Validated => &[
                Self::Denied,
                Self::AwaitingApproval,
                Self::FailedPreDispatch,
                Self::CancelledPreDispatch,
                Self::Dispatching,
            ],
            Self::AwaitingApproval => &[
                Self::Denied,
                Self::ApprovalExpired,
                Self::FailedPreDispatch,
                Self::CancelledPreDispatch,
                Self::Dispatching,
            ],
            Self::Dispatching => &[
                Self::Succeeded,
                Self::FailedPreDispatch,
                Self::FailedReported,
                Self::UnknownAfterDispatch,
                Self::CancelledAfterDispatch,
            ],
            Self::UnknownAfterDispatch => &[
                Self::Dispatching,
                Self::ResolvedApplied,
                Self::ResolvedNotApplied,
                Self::ResolvedAbandoned,
            ],
            Self::CancelledAfterDispatch => &[
                Self::ResolvedApplied,
                Self::ResolvedNotApplied,
                Self::ResolvedAbandoned,
            ],
            Self::FailedPreDispatch | Self::FailedReported => &[Self::Dispatching],
            Self::RejectedInvalid
            | Self::Denied
            | Self::ApprovalExpired
            | Self::Succeeded
            | Self::CancelledPreDispatch
            | Self::ResolvedApplied
            | Self::ResolvedNotApplied
            | Self::ResolvedAbandoned => &[],
        };
        if allowed.contains(&next) {
            Ok(next)
        } else {
            Err(IllegalTransition)
        }
    }

    #[must_use]
    pub fn is_unknown(self) -> bool {
        match self {
            Self::UnknownAfterDispatch | Self::CancelledAfterDispatch => true,
            Self::Created
            | Self::Validated
            | Self::RejectedInvalid
            | Self::Denied
            | Self::AwaitingApproval
            | Self::ApprovalExpired
            | Self::Dispatching
            | Self::Succeeded
            | Self::FailedPreDispatch
            | Self::FailedReported
            | Self::CancelledPreDispatch
            | Self::ResolvedApplied
            | Self::ResolvedNotApplied
            | Self::ResolvedAbandoned => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Effect, ExecutionState as S};

    #[test]
    fn unknown_effect_is_effectful() {
        assert!(Effect::Unknown.is_effectful());
        assert!(!Effect::ReadOnly.is_effectful());
    }

    #[test]
    fn unknown_remains_distinct_from_failure() {
        let state = S::Dispatching.transition(S::UnknownAfterDispatch).unwrap();
        assert!(state.is_unknown());
        assert!(state.transition(S::FailedReported).is_err());
    }

    #[test]
    fn invalid_transition_is_an_error() {
        assert!(S::Created.transition(S::Succeeded).is_err());
        assert!(S::Denied.transition(S::Dispatching).is_err());
    }

    #[test]
    fn approval_states_preserve_pre_dispatch_certainty() {
        let pending = S::Validated.transition(S::AwaitingApproval).unwrap();
        assert!(!pending.is_unknown());
        assert_eq!(
            pending.transition(S::ApprovalExpired),
            Ok(S::ApprovalExpired)
        );
        assert_eq!(pending.transition(S::Denied), Ok(S::Denied));
        assert_eq!(pending.transition(S::Dispatching), Ok(S::Dispatching));
        assert!(S::ApprovalExpired.transition(S::Dispatching).is_err());
        assert!(S::Denied.transition(S::Dispatching).is_err());
    }

    #[test]
    fn deadline_and_cancellation_before_dispatch_are_terminal() {
        assert_eq!(
            S::Created.transition(S::FailedPreDispatch),
            Ok(S::FailedPreDispatch)
        );
        assert_eq!(
            S::Created.transition(S::CancelledPreDispatch),
            Ok(S::CancelledPreDispatch)
        );
        assert_eq!(
            S::Validated.transition(S::FailedPreDispatch),
            Ok(S::FailedPreDispatch)
        );
        assert_eq!(
            S::Validated.transition(S::CancelledPreDispatch),
            Ok(S::CancelledPreDispatch)
        );
        assert_eq!(
            S::AwaitingApproval.transition(S::FailedPreDispatch),
            Ok(S::FailedPreDispatch)
        );
        assert_eq!(
            S::AwaitingApproval.transition(S::CancelledPreDispatch),
            Ok(S::CancelledPreDispatch)
        );
        // A new attempt may follow a core-authorized retry. The runtime, not
        // this state table, checks the retry's identity and evidence.
        assert!(S::FailedPreDispatch.transition(S::Dispatching).is_ok());
        assert!(S::CancelledPreDispatch.transition(S::Dispatching).is_err());
        assert!(S::Dispatching.transition(S::CancelledPreDispatch).is_err());
        assert!(S::Dispatching.transition(S::CancelledAfterDispatch).is_ok());
        assert!(S::CancelledAfterDispatch.is_unknown());
    }
}
