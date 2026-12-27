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
