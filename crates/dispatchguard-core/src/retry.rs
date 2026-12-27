//! MCP transport evidence and retry classification (FR-007).

use crate::contract::RetryPolicy;
use crate::state::{Effect, ExecutionState, FailureSemantics, RetryDecision};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpEvidence {
    ProvenLocalBeforeWrite,
    VerifiedServerRejection { http_status: u16, code: Option<i32> },
    HttpStatus(u16),
    TransportInterrupted,
    CallerCancelled,
    CallerTimeout,
    IncompleteWireLimit,
    ToolResult { is_error: bool },
    UnexpectedInputRequired,
    UnlistedProtocolError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McpClassification {
    pub state: ExecutionState,
    pub retry: RetryDecision,
    pub needs_guard: bool,
    pub output_withheld: bool,
    pub reason_code: &'static str,
}

/// `provider_retry_bound` is true only after the core has checked the exact
/// same invocation, key, arguments and provider window. A declaration alone
/// must not set it.
pub fn classify_mcp(
    evidence: McpEvidence,
    effect: Effect,
    failure_semantics: FailureSemantics,
    retry_policy: RetryPolicy,
    provider_retry_bound: bool,
) -> McpClassification {
    match evidence {
        McpEvidence::ProvenLocalBeforeWrite => McpClassification {
            state: ExecutionState::FailedPreDispatch,
            retry: if retry_policy.allow_proven_pre_dispatch {
                RetryDecision::AllowRetry
            } else {
                RetryDecision::DenyRetry
            },
            needs_guard: false,
            output_withheld: false,
            reason_code: "PROVEN_LOCAL",
        },
        McpEvidence::VerifiedServerRejection { http_status, code }
            if matches!(http_status, 401 | 403)
                || (http_status < 500 && matches!(code, Some(-32020 | -32601))) =>
        {
            McpClassification {
                state: ExecutionState::FailedPreDispatch,
                retry: RetryDecision::DenyRetry,
                needs_guard: false,
                output_withheld: false,
                reason_code: "SERVER_REJECTED",
            }
        }
        McpEvidence::ToolResult { is_error: false } => McpClassification {
            state: ExecutionState::Succeeded,
            retry: RetryDecision::DenyRetry,
            needs_guard: false,
            output_withheld: false,
            reason_code: "COMPLETE",
        },
        McpEvidence::ToolResult { is_error: true } => {
            let ambiguous = effect.is_effectful() && failure_semantics == FailureSemantics::Unknown;
            McpClassification {
                state: ExecutionState::FailedReported,
                retry: if ambiguous {
                    if provider_retry_bound {
                        RetryDecision::AllowRetry
                    } else {
                        RetryDecision::DenyRetry
                    }
                } else if retry_policy.allow_atomic_reported_failure {
                    RetryDecision::AllowRetry
                } else {
                    RetryDecision::DenyRetry
                },
                needs_guard: ambiguous,
                output_withheld: false,
                reason_code: "TOOL_REPORTED_ERROR",
            }
        }
        McpEvidence::UnexpectedInputRequired => McpClassification {
            state: ExecutionState::FailedReported,
            retry: RetryDecision::DenyRetry,
            needs_guard: effect.is_effectful() && failure_semantics == FailureSemantics::Unknown,
            output_withheld: false,
            reason_code: "UNSUPPORTED_INPUT_REQUEST",
        },
        McpEvidence::IncompleteWireLimit => unknown_classification(
            effect,
            retry_policy,
            provider_retry_bound,
            true,
            "WIRE_LIMIT_INCOMPLETE",
        ),
        McpEvidence::CallerCancelled => McpClassification {
            state: ExecutionState::CancelledAfterDispatch,
            retry: RetryDecision::DenyRetry,
            needs_guard: effect.is_effectful(),
            output_withheld: false,
            reason_code: "CALLER_CANCELLED",
        },
        McpEvidence::CallerTimeout => McpClassification {
            state: ExecutionState::UnknownAfterDispatch,
            retry: RetryDecision::DenyRetry,
            needs_guard: effect.is_effectful(),
            output_withheld: false,
            reason_code: "DEADLINE_EXCEEDED",
        },
        McpEvidence::HttpStatus(status) if status >= 500 => unknown_classification(
            effect,
            retry_policy,
            provider_retry_bound,
            false,
            "HTTP_5XX",
        ),
        McpEvidence::VerifiedServerRejection { .. }
        | McpEvidence::HttpStatus(_)
        | McpEvidence::TransportInterrupted
        | McpEvidence::UnlistedProtocolError => unknown_classification(
            effect,
            retry_policy,
            provider_retry_bound,
            false,
            "TRANSPORT_UNKNOWN",
        ),
    }
}

fn unknown_classification(
    effect: Effect,
    retry_policy: RetryPolicy,
    provider_retry_bound: bool,
    output_withheld: bool,
    reason_code: &'static str,
) -> McpClassification {
    let needs_guard = effect.is_effectful();
    let retry = if needs_guard {
        if provider_retry_bound {
            RetryDecision::AllowRetry
        } else {
            RetryDecision::DenyRetry
        }
    } else if retry_policy.allow_read_only_unknown {
        RetryDecision::AllowRetry
    } else {
        RetryDecision::DenyRetry
    };
    McpClassification {
        state: ExecutionState::UnknownAfterDispatch,
        retry,
        needs_guard,
        output_withheld,
        reason_code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_preprocessing_rejections_are_narrow() {
        for evidence in [
            McpEvidence::VerifiedServerRejection {
                http_status: 401,
                code: None,
            },
            McpEvidence::VerifiedServerRejection {
                http_status: 403,
                code: None,
            },
            McpEvidence::VerifiedServerRejection {
                http_status: 400,
                code: Some(-32020),
            },
            McpEvidence::VerifiedServerRejection {
                http_status: 404,
                code: Some(-32601),
            },
        ] {
            assert_eq!(
                classify_mcp(
                    evidence,
                    Effect::Unknown,
                    FailureSemantics::Unknown,
                    RetryPolicy::default(),
                    false
                )
                .state,
                ExecutionState::FailedPreDispatch
            );
        }
        for evidence in [
            McpEvidence::VerifiedServerRejection {
                http_status: 500,
                code: Some(-32601),
            },
            McpEvidence::VerifiedServerRejection {
                http_status: 400,
                code: Some(-32602),
            },
            McpEvidence::UnlistedProtocolError,
        ] {
            assert_eq!(
                classify_mcp(
                    evidence,
                    Effect::Unknown,
                    FailureSemantics::Unknown,
                    RetryPolicy::default(),
                    false
                )
                .state,
                ExecutionState::UnknownAfterDispatch
            );
        }
    }

    #[test]
    fn ambiguous_effects_keep_guard_even_for_bound_retry() {
        let policy = RetryPolicy::default();
        for evidence in [
            McpEvidence::HttpStatus(502),
            McpEvidence::HttpStatus(504),
            McpEvidence::TransportInterrupted,
            McpEvidence::IncompleteWireLimit,
        ] {
            let denied = classify_mcp(
                evidence,
                Effect::Unknown,
                FailureSemantics::Unknown,
                policy,
                false,
            );
            assert_eq!(denied.state, ExecutionState::UnknownAfterDispatch);
            assert!(denied.needs_guard);
            assert_eq!(denied.retry, RetryDecision::DenyRetry);
            let bound = classify_mcp(
                evidence,
                Effect::Write,
                FailureSemantics::Unknown,
                policy,
                true,
            );
            assert_eq!(bound.retry, RetryDecision::AllowRetry);
            assert!(bound.needs_guard);
        }
    }

    #[test]
    fn tool_error_is_reported_and_never_pre_dispatch() {
        let policy = RetryPolicy {
            allow_atomic_reported_failure: true,
            ..RetryPolicy::default()
        };
        let atomic = classify_mcp(
            McpEvidence::ToolResult { is_error: true },
            Effect::Write,
            FailureSemantics::Atomic,
            policy,
            false,
        );
        assert_eq!(atomic.state, ExecutionState::FailedReported);
        assert_eq!(atomic.retry, RetryDecision::AllowRetry);
        assert!(!atomic.needs_guard);
        let unknown = classify_mcp(
            McpEvidence::ToolResult { is_error: true },
            Effect::Write,
            FailureSemantics::Unknown,
            policy,
            false,
        );
        assert_eq!(unknown.retry, RetryDecision::DenyRetry);
        assert!(unknown.needs_guard);
        let unsupported = classify_mcp(
            McpEvidence::UnexpectedInputRequired,
            Effect::Unknown,
            FailureSemantics::Unknown,
            policy,
            false,
        );
        assert_eq!(unsupported.state, ExecutionState::FailedReported);
        assert_eq!(unsupported.reason_code, "UNSUPPORTED_INPUT_REQUEST");
    }
}
