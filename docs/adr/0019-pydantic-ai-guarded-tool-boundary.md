# ADR-0019: Pydantic AI guarded tool boundary

**Date**: 2026-12-28
**Status**: accepted
**Deciders**: Project owner

## Context

PRD FR-015 requires one framework adapter that surfaces ambiguous outcomes without inviting replay. FR-007 requires the unresolved-action guard to block a model's new call after an uncertain effect. The current `Runtime.invoke`/`resume` results carry state and retry decision but lack explicit model-safe fields and a reliable uncertainty marker for `FAILED_REPORTED`. A framework may also parse raw model JSON before DispatchGuard sees it.

## Decision

Use Pydantic AI's custom async toolset for an explicit allowlist of registered DispatchGuard tools. A guarded-agent check rejects other executable tool paths. Every parsed, executable call goes through `Runtime.invoke`; no adapter callback executes the underlying target or retries a runtime result. `UNKNOWN_AFTER_DISPATCH` and uncertain-effect `FAILED_REPORTED` are neutral structured model results, never `ToolFailed` or `ModelRetry`; a core-classified `FAILED_REPORTED` without uncertain effect may use `ToolFailed`. The Rust guard remains the enforcement boundary if the model makes another call.

Add core-owned `effect_uncertain`, `do_not_retry`, and fixed redacted `model_message` fields through the thin PyO3 and Python result surfaces. Expose a read-only definition of registered tools for toolset construction. Validate raw model JSON in Rust before lossy parsing when Pydantic provides it; document and test provider paths that expose only parsed arguments. These additions grant no new retry, dispatch, or approval authority.

Use Pydantic deferral for an `AWAITING_APPROVAL` run boundary, while a trusted host retains the invocation and original arguments, authenticates the approver, and calls DispatchGuard `issue_approval` and `resume`. Pydantic approval flags and client-supplied deferred results do not authorize execution. A trusted host callback supplies `HostContext`. Runtime deadlines govern tool execution; framework per-tool timeout is disabled because it produces retry feedback. Agent-run cancellation reaches the host, while the journal and guard retain the execution evidence.

## Alternatives Considered

### OpenAI Agents SDK custom FunctionTool

- **Pros**: Async handler receives JSON arguments and can return structured tool output.
- **Cons**: It provides no stronger native unknown-outcome carrier for this slice.
- **Why not**: The owner chose Pydantic AI after both hooks were reviewed; Pydantic's toolset and deferral APIs fit the selected integration.

### Pydantic ToolFailed for every non-success

- **Pros**: Does not consume Pydantic's per-tool retry budget.
- **Cons**: Records unknown outcomes as failed tool results.
- **Why not**: It would violate the unknown-is-not-failure invariant.

### Framework-owned approval or retry

- **Pros**: Smaller bridge.
- **Cons**: Would bypass DispatchGuard's bound token, final policy check, and unresolved-action guard.
- **Why not**: These authorities remain in Rust and the authenticated host.

## Consequences

### Positive

- One framework can expose guarded callable and reviewed MCP tools without changing core execution states.
- Model-visible uncertainty stays explicit while repeated effectful calls are blocked by the durable guard.

### Negative

- The optional Pydantic dependency needs a bounded compatibility range, release-specific hook probes, and license review.
- Raw JSON cannot be checked byte-for-byte when a provider supplies only parsed arguments; malformed pre-call rejection may occur before `Runtime.invoke`.
- Deferral needs host-managed pending correlation; DispatchGuard pending approvals do not survive restart.

### Risks

- Framework tool registration, callbacks, capabilities, output functions, or timeout settings could bypass or relabel the boundary. Setup checks and live framework tests must reject unsupported executable paths.
- Cancellation after dispatch may discard a framework-visible return. The host must use DispatchGuard's journal, audit, and unresolved guard before starting another run.

This decision follows [ADR-0002](0002-core-state-transitions.md), [ADR-0003](0003-dispatch-permit-consumption.md), [ADR-0004](0004-minimal-policy-and-unresolved-action-guard.md), [ADR-0005](0005-ffi-errors-panics-and-gil.md), [ADR-0006](0006-async-python-invocation-api.md), [ADR-0010](0010-offline-bounded-json-schema-validation.md), [ADR-0012](0012-single-use-approval-binding.md), [ADR-0013](0013-two-phase-callable-admission-and-deadline.md), [ADR-0015](0015-trusted-official-sdk-mcp-transport.md), and [ADR-0016](0016-core-authorized-mcp-retry-idempotency.md).
