# ADR-0002: Core state transitions and outcome certainty

**Date**: 2026-12-17
**Status**: accepted
**Deciders**: Project owner

## Context

PRD FR-006 requires ambiguous outcomes to remain distinguishable from confirmed failures. The walking skeleton must handle pre-dispatch rejection, durable `DISPATCHING`, definitive results, and recovery without allowing adapters or bindings to invent state transitions. AGENTS.md requires one legal transition function and typed errors for illegal transitions.

## Decision

Use one exhaustive transition function in the Rust core. Before `DISPATCHING`, reject invalid or unauthorized calls without invoking the target. After durable `DISPATCHING`, allow a confirmed result only with definitive evidence; otherwise preserve `UNKNOWN_AFTER_DISPATCH`. Reject illegal transitions with a typed error.

For the walking skeleton, the legal transitions are:

| From | Allowed next states |
| --- | --- |
| `CREATED` | `VALIDATED`, `REJECTED_INVALID`, `CANCELLED_PRE_DISPATCH` |
| `VALIDATED` | `DENIED`, `FAILED_PRE_DISPATCH` if the journal fails, `CANCELLED_PRE_DISPATCH`, `DISPATCHING` |
| `DISPATCHING` | `SUCCEEDED`, `FAILED_PRE_DISPATCH` only with proof the callable never started, `FAILED_REPORTED`, `UNKNOWN_AFTER_DISPATCH`, `CANCELLED_AFTER_DISPATCH` |
| `UNKNOWN_AFTER_DISPATCH` or `CANCELLED_AFTER_DISPATCH` | `RESOLVED_APPLIED`, `RESOLVED_NOT_APPLIED`, `RESOLVED_ABANDONED` through authenticated resolution |

All other transitions return a typed error. Restart maps unfinished `DISPATCHING` to `UNKNOWN_AFTER_DISPATCH`. A reported failure with unknown effect keeps `FAILED_REPORTED` as its terminal state while its separate unresolved-action record requires resolution.

ADR-0016 extends this walking-skeleton table for MCP attempt-scoped retries. A core-authorized new attempt of the same invocation may move from `FAILED_PRE_DISPATCH`, `FAILED_REPORTED`, or `UNKNOWN_AFTER_DISPATCH` to a new durable `DISPATCHING` attempt. The transition table alone grants no retry authority; the core also checks the prior evidence, exact arguments and key, policy, guard, deadline, provider window, and attempt cap. New invocations remain blocked by an unresolved effectful action.

## Alternatives Considered

### State changes in each adapter

- **Pros**: Each adapter can express its transport details locally.
- **Cons**: Adapters may disagree on certainty and may bypass core rules.
- **Why not**: Execution semantics must be authoritative in the core.

### Generic failure for lost responses

- **Pros**: Simpler result model.
- **Cons**: Hides a possible effect and invites unsafe retry.
- **Why not**: Violates FR-006 and AGENTS.md invariant 1.

## Consequences

### Positive

- Illegal transitions are explicit errors.
- Adapters share the same certainty semantics.

### Negative

- The core must model evidence from adapters without depending on them.

### Risks

- The exact transition table and evidence mapping must be checked against PRD section 5.4 and tested, including pre-dispatch and post-dispatch panic paths.
