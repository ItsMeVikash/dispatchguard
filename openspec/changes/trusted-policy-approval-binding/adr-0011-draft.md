# ADR-0011: Bounded Python policy callback under core authorization

**Date**: 2026-12-21
**Status**: proposed
**Deciders**: Project owner

## Context

FR-005 requires a trusted policy interface that sees validated arguments, returns `ALLOW`, `DENY`, or `REQUIRE_APPROVAL`, times out to denial, and is checked inside the core immediately before dispatch. The existing implementation has a Rust allowlist only. The owner requires a Python policy callback, but the Rust core must remain synchronous and independent of Python and any async runtime. A Python callback can block or raise while holding the GIL.

## Decision

The Rust core defines a synchronous `PolicyEvaluator` interface and owns decision acceptance, state transitions, guard recheck, journal write, and permit issuance. A PyO3 implementation invokes the trusted Python callback through a bounded worker pool. The current allowlist is a hard ceiling checked before callback invocation. The callback receives trusted context and bounded metadata, registered contract, and core-validated arguments; it returns only one of the three typed decisions. A nonempty developer-assigned `policy_version` is required for a custom callback; allowlist-only registration uses a fixed built-in version.

Timeout, worker saturation, exception, invalid callback output, or binding panic denies with a redacted result and zero target calls. A timed-out worker may finish later, but its result is discarded and cannot obtain a permit. The Python async API schedules native policy work off the event loop; PyO3 releases the GIL during Rust and journal work, acquires it only to invoke the callback, and contains panics. After callback completion and immediately before `DISPATCHING`, the core rechecks the unresolved-action guard and current authorization; the journal transaction repeats the guard check. Ordinary allowlist, policy, and guard denials become redacted `InvocationResult(state="DENIED")` values. Operational and programmer errors remain typed exceptions.

The worker capacity and positive policy timeout are host-configurable with conservative documented defaults chosen by measurement. No unbounded callback queue or background callback result may issue a permit. This does not add a general policy language.

## Alternatives Considered

### Declarative policy only

- **Pros**: Smallest core-only boundary.
- **Cons**: Does not meet the owner's requested trusted Python callback use case.
- **Why not**: The owner selected a callback.

### Invoke Python directly without a bounded worker

- **Pros**: Simpler bridge.
- **Cons**: A blocked callback could stall invocation indefinitely and violate PRD timeout/deny semantics.
- **Why not**: It cannot fail closed under a hung callback.

### Let Python authorize before calling the core

- **Pros**: Keeps the core unaware of callbacks.
- **Cons**: A direct native caller could bypass the precheck; final authorization would not be core-owned.
- **Why not**: Violates AGENTS.md invariant 6 and PRD §7.

## Consequences

### Positive

- Host code can make contextual approval decisions without granting model data authority.
- Callback failures and saturation have deterministic deny behavior.
- The Rust core remains runtime-agnostic and the single-use permit remains the dispatch gate.

### Negative

- A timed-out Python callback may continue running and occupy a bounded worker until it returns.
- Callback execution adds overhead to the read-only path; latency must be measured separately from allowlist-only calls.
- Ordinary denial handling is a documented public API migration.

### Risks

- A callback with side effects may continue after timeout. The host must treat policy callbacks as decision functions; the runtime discards late results and never dispatches from them.
- A callback could leak data through its own host-side logging. DispatchGuard will not log callback inputs or exception text, and security tests will exercise its own surfaces.
