## Why

The callable path can durably dispatch a synchronous target, but it does not execute returned awaitables, enforce an invocation deadline or output cap, or bound general callable concurrency. A caller can therefore receive a false success for an async target or admit more work than the host can safely run. The next build step in [AGENTS.md](../../../AGENTS.md) and Phase 3 of the [PRD](../../../docs/PRD.md) is the complete callable execution and limits slice.

## What Changes

- Execute synchronous Python callables and awaitable results, including `async def` and async callable objects, through the same permit-gated path. Reject known async-generator targets at registration; an unexpected generator return after dispatch is unknown and guarded, without iteration. Do not add streaming-result support.
- Apply one effective absolute deadline from trusted host context or a finite runtime default, capped by the registered contract. Approval wait holds no execution slot; `resume()` uses a fresh deadline.
- Add a no-permit Rust policy preflight, bounded Python admission, and a final Rust guard/policy/approval recheck. The final core phase verifies an invocation-bound admission lease before it durably writes `DISPATCHING` and issues a permit. Direct native calls cannot bypass active-call capacity.
- Add finite, configurable global and per-tool active-call limits and a bounded, work-conserving waiting queue per `Runtime`. Bound preflight worker submissions separately so policy checks cannot accumulate without limit. A continuing sync worker or async task retains its slot after caller timeout or cancellation until it actually exits. Full capacity returns a redacted core-issued `FAILED_PRE_DISPATCH`/`OVERLOADED` result.
- Distinguish pre-dispatch deadline and cancellation from post-dispatch uncertainty. Finalize committed invocations conservatively across native-commit races, never abandon a possible permit, and keep the effectful unresolved-action guard. Return cancellation results through the public async API.
- Bound callable output using compact UTF-8 JSON after execution. Return `output_withheld` and a redacted reason for oversized, non-JSON-serializable, or normalization-timed-out output without changing an already confirmed success. Record withholding metadata in the core-built result and audit event; keep raw output in Python.
- **BREAKING:** non-JSON-serializable Python return objects that were previously exposed as `value` will now be withheld. Cancellation that previously propagated from some pre-dispatch stages will return a typed cancellation result.

The owner-approved scope and 23 behavioral decisions are recorded in [grill-qa.md](grill-qa.md). Full retry/idempotency behavior (FR-007), audit delivery (FR-011), MCP and framework adapters, and cross-process admission are separate P0 or later work.

## Capabilities

### New Capabilities

- `python-callable-execution-limits`: Async and sync callable execution, absolute deadlines, cancellation, bounded admission, output withholding, and callable evidence mapping.

### Modified Capabilities

- `durable-tool-dispatch`: Require a core-verifiable admission lease before durable dispatch; add deadline, cancellation, and overload outcomes while preserving permit and guard behavior.
- `native-python-boundary`: Transport admission leases and withholding metadata, run native work off event loops, and expose Phase 3 result fields without leaking raw output.
- `trusted-policy-approval`: Split preflight from the final core authorization check; ensure approval wait holds no slot and resumed dispatch uses fresh deadline and admission.

## Impact

**Requirements and affected layers.** This covers FR-002, FR-008, FR-009, and FR-010 in PRD §§6–8, 12.2, 13–16, while preserving the FR-005/006/007/013/014/022 boundaries. The [technical context](../../project.md) and [decision record](grill-qa.md) govern the design. The Rust core owns legal states, guard and policy rechecks, lease verification, permit issuance, final result metadata, and journal ordering. The PyO3 binding carries typed requests, leases, results, and redacted metadata; it releases the GIL for native I/O and contains panics. Python owns asyncio deadlines, thread-safe waiting and worker lifetimes, callable execution, and bounded output encoding. The callable adapter gains its evidence table. MCP and framework integrations and the test-only Python reference are not extended by this slice. No dependency, Rust/Python minimum, or wheel-matrix change is proposed.

**Invariants and tests.** AGENTS.md §2 items 1–4, 6–7, and 11 require an unknown result with its flag, `UNKNOWN` effect as effectful, durable `DISPATCHING` before a target action, no ambiguous effectful replay, immediate core authorization, a single-use permit, and contained native panics. Item 9 requires redacted timeout, overload, output, audit, journal, and error surfaces. Item 8's approval binding and item 10's JCS hashes remain unchanged; item 5's MCP mapping is untouched. Item 12 forbids claims that local cancellation stops remote effects. Tests must show zero target calls and no dispatch row for invalid, denied, awaiting-approval, cancelled-before-dispatch, expired-before-dispatch, and overloaded calls; 10× overload must bound queue, task count, and memory. Deterministic FFI, fault, security, conformance, event-loop, and three-platform wheel tests must cover cancellation races, late worker completion, withholding, and guard persistence.

**ADR impact.** Required before design is final: an ADR for the two-phase policy/admission boundary, core-verified lease lifecycle, deadline and cancellation transitions, and native commit race; and an ADR for callable output normalization, withholding, FFI metadata, and public result changes. These affect execution states, FFI and error mapping, DispatchPermit issuance, public API, and adapter evidence. Journal durability and approval-token format do not change; the journal schema may need an audit metadata migration only if the design demonstrates it is required. Hashing and canonicalization formats, MCP protocol mapping, retry rules, dependency direction, minimum versions, and the wheel matrix remain unchanged. A C4 component view and Gherkin scenarios are required before apply.

**Primary risks.** Queued or cancelled work could receive a permit; a policy preflight could be mistaken for final authorization; a timeout during SQLite commit could strand an invocation; a sync worker or cancellation-suppressing coroutine could outlive the caller and silently free capacity; output normalization could block an event loop or expose a large value; and cross-thread calls could exceed per-runtime limits. The design and tests must make each boundary explicit and fail closed.
