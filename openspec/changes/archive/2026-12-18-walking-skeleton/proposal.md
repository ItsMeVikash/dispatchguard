## Why

The repository has no executable path that can test DispatchGuard's central claim: a tool call must be durably recorded before dispatch and must retain an unknown outcome after an ambiguous failure. A small end-to-end slice is needed now to test that claim, the Rust/Python boundary, and wheel delivery while product validation Gates A and B run in parallel.

## What Changes

- Replace the single Rust binary scaffold with the planned two-crate workspace: a synchronous `dispatchguard-core` and a thin PyO3 binding crate exposing `dispatchguard._native`.
- Add the minimal execution state machine, SQLite journal and restart recovery, invocation-bound single-use `DispatchPermit`, typed FFI errors and panic containment, and one synchronous Python callable execution path.
- Permit that callable to dispatch only after minimal trusted, fail-closed policy and unresolved-action checks in the core. An ambiguous effectful outcome creates a persistent block for the same tenant, tool, and scope. Include a minimal `resolve()` path callable only by an authenticated host actor to clear that block after a recorded decision. Full policy allowlists, approval tokens, and richer guard management remain later milestones.
- Add tests for the touched invariants, including pre-dispatch journal failure, ambiguous outcome and recovery, denied or guard-blocked zero dispatch, permit misuse, secret redaction, and FFI panic behavior. Build and clean-install-test wheels in CI on the platforms claimed for this slice.
- Run product validation Gates A and B alongside this change and gather Gate D evidence from the walking skeleton. Gate results must be reported from evidence, not inferred from implementation.

This change does not add contract hashing or drift policies, the MCP adapter, asynchronous callable scheduling, framework integration, full approval flows, or P1/P2 features. It does not promise exactly-once execution, remote rollback on cancellation, or multi-replica deduplication.

## Capabilities

### New Capabilities

- `durable-tool-dispatch`: Trusted pre-dispatch checks, legal execution states, durable journaling, single-use permit, unknown-outcome recovery, conservative replay blocking, and authenticated resolution for the first Python callable path.
- `native-python-boundary`: Thin native bindings, typed errors, panic containment, GIL-safe journal operations, and the first Python-facing invocation path.
- `walking-skeleton-delivery`: Build and clean-install verification of the first wheel matrix in CI, with test evidence for Gate D.

### Modified Capabilities

None. No existing OpenSpec capability specifications are present.

## Impact

**Requirements:** [PRD](../../../docs/PRD.md) sections 4, 5.4–5.5, 7, 12, 14.3–14.5, 15, and 19; FR-006, FR-013, and FR-022, with the minimum pre-dispatch and replay protections of FR-005 and FR-007 and a minimal `resolve()` path from FR-014. See the proposed [technical context](../../project.md) and [engineering invariants](../../../AGENTS.md). The complete FR-005/007/014 feature sets are outside this slice.

**Affected layers:** Rust core owns execution semantics and persistence; PyO3 translates types and contains panics; the Python API and one callable adapter schedule and perform the call. No MCP or framework integration is added. The pure-Python reference implementation is not shipped and is not needed until the hashing/conformance milestone.

**Invariants touched:** AGENTS.md §2 items 1–4, 6–7, 9, and 11–12. Tests must show unknown is preserved, `DISPATCHING` is durable before dispatch, effectful unknown and `UNKNOWN` effect block replay, policy denial prevents invocation, a permit is required and single-use, secrets stay out of persistence and errors, panics are contained, and no unsupported execution guarantee is claimed. Item 8's approval format and item 10's JCS hashing are reserved for later changes; item 5 applies when MCP is added.

**ADR impact:** Material decisions requiring review before implementation are the state transition and recovery table, SQLite durability and journal schema, minimal policy and guard semantics, `DispatchPermit` lifetime and consumption, FFI error mapping and panic behavior, public Python API shape, dependency selection, minimum Python version and Rust MSRV, and first claimed wheel matrix. Hash format, approval token format, and MCP version/error-code mapping are deferred because those capabilities are excluded from this slice. Candidate dependencies must be version- and license-checked before selection.

**Primary risks:** A simplified slice could accidentally allow dispatch without required checks, lose `DISPATCHING` on crash, misclassify an unknown outcome, or block the event loop during journal I/O. The design and specifications must make these failure paths explicit before implementation.
