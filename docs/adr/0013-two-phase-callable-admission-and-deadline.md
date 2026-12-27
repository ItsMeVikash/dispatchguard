# ADR-0013: Two-phase callable admission and deadline boundary

**Date**: 2026-12-22
**Status**: accepted
**Deciders**: Project owner

## Context

PRD §7 orders policy before admission and requires final authorization, durable `DISPATCHING`, and permit issuance inside the Rust core. PRD §14.3 assigns asyncio deadlines, cancellation, and waiting to Python. The current native `prepare()` combines policy evaluation with journal commit, while the callable runs through an unbounded default executor. This prevents safe queueing between policy and dispatch. The [locked decisions](../../openspec/changes/archive/2026-12-22-python-callable-execution-limits/grill-qa.md) require a bounded, thread-safe per-runtime scheduler and an unbypassable core admission check.

## Decision

The core introduces a no-permit preflight that validates arguments, checks the guard, and evaluates policy. `DENY` or `REQUIRE_APPROVAL` returns the existing redacted result without acquiring capacity. An allowed call keeps its invocation identity and waits in a bounded, work-conserving Python queue. Python uses a thread-safe coordinator so separate event loops and threads share per-runtime global and per-tool limits. It asks the core for an opaque admission lease bound to that invocation and tool; Rust counts active leases and enforces the configured caps. Queueing never creates a `DISPATCHING` row or permit.

The final native phase requires the lease, repeats the guard and current policy or approval check, checks the remaining deadline, then atomically performs the existing journal operation before issuing a `DispatchPermit`. The preflight alone grants no dispatch authority. If current policy newly requires approval at the final check, the core returns `AWAITING_APPROVAL` without dispatch and the lease is released. Approval wait holds no slot; `resume()` uses a fresh host context and deadline, verifies the pending approval without consuming its nonce during preflight, and retains atomic nonce use with the final `DISPATCHING` commit. A late preflight callback or an expired queued call cannot issue a permit. Direct native entry points must honor the lease requirement; they may attempt immediate admission but cannot exceed core capacity.

`HostContext.deadline` is an optional timezone-aware UTC instant. At invocation entry Python converts it to an asyncio monotonic deadline and applies the finite configured default and the contract's `max_execution_time_ms` as upper bounds. The same budget covers preflight, admission, execution, and output normalization; approval wait is excluded. The final Rust call receives only a remaining duration and checks it before the journal commit. If cancellation or expiry races that native call, Python awaits its outcome. If `DISPATCHING` committed, it owns and conservatively finalizes the permit without starting the target; an effectful unknown retains the unresolved-action guard. It never abandons a possible permit.

Pre-dispatch expiry returns core-issued `FAILED_PRE_DISPATCH` with a redacted deadline reason; pre-dispatch caller cancellation returns `CANCELLED_PRE_DISPATCH`. If callable execution remains unresolved after dispatch, expiry returns `UNKNOWN_AFTER_DISPATCH` and caller cancellation returns `CANCELLED_AFTER_DISPATCH`, both with `unknown=true`; target-side `CancelledError` without caller cancellation is unknown. Identifiable async-generator targets are rejected at registration; an unexpected generator returned after dispatch is not iterated and is unknown rather than a false success. Both post-dispatch uncertain outcomes preserve effectful replay protection. `invoke()` and `resume()` return cancellation results after required cleanup, including under repeated caller cancellation. A sync worker or async task that continues after the caller's result retains its lease until it actually exits, and its late value never changes the finalized outcome. An overloaded queue returns core-issued `FAILED_PRE_DISPATCH`/`OVERLOADED` without a dispatch row or target call.

Capacity is scoped to one `Runtime` instance, not across processes or separate instances. Queue entries are admitted FIFO among currently eligible tools; cancelled and expired entries are removed. A finite global active limit, per-tool active limit, and waiting capacity are trusted, configurable values with measured and documented defaults. Native preflight submissions have a separate bounded active and waiting capacity; saturation returns redacted `OVERLOADED` before policy and cannot accumulate unbounded default-executor work. Rust remains synchronous and runtime-agnostic; Python owns timers, waiting, and worker lifetimes. PyO3 transports only opaque leases, invocation identifiers, typed outcomes, and remaining budget, releases the GIL for native work, and contains pre/post-dispatch panics.

## Alternatives Considered

### Admit before all policy work

- **Pros**: Keep one native `prepare()` call.
- **Cons**: Invalid or denied calls occupy scarce execution capacity and admission precedes policy, contrary to PRD §7.
- **Why not**: It changes the required lifecycle ordering.

### Keep all limits in Python

- **Pros**: Simpler native interface.
- **Cons**: A direct native dispatch path can bypass admission, contrary to PRD §7's core-owned dispatch step.
- **Why not**: The final core boundary must verify capacity before journal and permit.

### Cancel a running thread or release its slot when the caller leaves

- **Pros**: Capacity becomes available quickly.
- **Cons**: Python cannot stop a running sync callable, and an async callable can suppress cancellation.
- **Why not**: It would hide continuing work and allow active calls to exceed limits.

## Consequences

### Positive

- Admission occurs before durable dispatch while authorization remains core-owned immediately before the commit.
- A timed-out or cancelled caller cannot create unbounded replacement work while its callable continues.
- Existing callers remain valid under a finite default deadline.

### Negative

- A policy callback may execute once during preflight and again just before dispatch; host callbacks must be decision functions.
- The native interface and runtime lifecycle gain an admission lease and an explicit preflight/final phase.
- A committed journal row may conservatively become unknown even when cancellation prevented the callable from starting.

### Risks

- A cancellation or panic between commit and target start can strand a permit; Python tracks the native outcome and finalizes conservatively, and restart recovery remains unknown.
- An async target can suppress cancellation indefinitely; its slot remains occupied, so subsequent overload is explicit.
- A host using multiple runtime instances gets separate limits; documentation must state this scope.
