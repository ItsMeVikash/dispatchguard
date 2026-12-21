## Why

The callable runtime now validates arguments but can only apply a principal allowlist. [PRD §5.3 and FR-005](../../../../docs/PRD.md) require trusted policy decisions and bound, single-use approvals before dispatch. Without this boundary, a host cannot safely pause a high-impact call for human review and then resume the same validated operation.

## What Changes

- Add a trusted Python policy callback that receives host context, registered contract, core-validated arguments, and bounded trusted metadata, and returns `ALLOW`, `DENY`, or `REQUIRE_APPROVAL`. A synchronous Rust policy interface owns the final pre-dispatch decision. The existing principal allowlist remains a hard ceiling, and registrations without callbacks retain allowlist-only behavior. Callback timeout, failure, invalid output, or bounded-worker saturation denies without dispatch.
- Add `AWAITING_APPROVAL`, `APPROVAL_EXPIRED`, and redacted `DENIED` public results. An awaiting result carries an immutable [redacted approval request](grill-qa.md) with binding identifiers, the three contract hashes, policy version, canonical-argument HMAC, and expiry. **BREAKING:** ordinary policy, allowlist, and guard denials return `InvocationResult(state="DENIED")` instead of `DispatchDeniedError`; host and storage misuse continue to use typed errors.
- Add trusted `issue_approval` and `resume` APIs. The host authenticates an approver; Rust enforces per-tool, tenant-scoped approver rules, signs a versioned JCS/HMAC token with a derived key, and verifies it at resume. A valid token is required for every pending resume. Resume revalidates arguments, rechecks the current policy, guard, contract hashes, and policy version, then atomically records nonce use and durable `DISPATCHING` before issuing the single-use permit. Pending approvals stay in memory and are lost on restart.
- Keep drift review (FR-016), execution deadlines and limits (FR-008–010), MCP/framework adapters (FR-003/015), and durable delivery of pre-dispatch audit events (FR-011) outside this change. The approval wait is excluded from a future execution deadline; `resume` receives a fresh deadline when FR-008 is implemented.

The owner locked the scope and security choices in [grill-qa.md](grill-qa.md). The user-visible outcome is a callable tool that can be denied, run, or paused for a human approval bound to the exact trusted invocation; no awaiting or denied call reaches its target.

## Capabilities

### New Capabilities

- `trusted-policy-approval`: Core-owned policy decisions, approval request and token binding, expiry, single-use nonce, and resume behavior.

### Modified Capabilities

- `durable-tool-dispatch`: Add awaiting/expired/denied state behavior, immediate reauthorization, atomic nonce and dispatch write, and preserve guard and permit ordering.
- `native-python-boundary`: Add bounded Python policy callback transport, redacted typed result mapping, GIL/event-loop behavior, and panic/timeout containment.
- `trusted-tool-contracts`: Extend trusted callable registration with policy version, optional callback, and per-tool, tenant-scoped approver rules without changing the three contract-hash field sets.

## Impact

**Requirements and layers.** This change covers FR-005 and the affected FR-001, FR-004, FR-006, FR-012–014, and FR-022 boundaries in the [PRD](../../../../docs/PRD.md). Rust core owns policy evaluation, approval verification, state transitions, HMAC/key handling, nonce persistence, journal ordering, guard checks, and permit issuance. PyO3 transports validated data and callback decisions while containing panics and releasing the GIL for journal work. The Python API schedules callbacks off the event loop and exposes the host authentication, approval, and resume calls. The callable adapter receives a permit only after core checks. MCP and framework integrations are unchanged; `reference/` may provide test-only token vectors and is never shipped. This follows the [technical context](../../../project.md).

**Invariants.** AGENTS.md §2 items 1–4 and 7 remain protected: an ambiguous effectful result stays unknown, `UNKNOWN` effect stays effectful, the unresolved-action guard blocks replay, `DISPATCHING` precedes any dispatch, and no adapter bypasses a single-use permit. Item 6 is expanded with deny-by-default policy immediately before dispatch. Item 8 gains binding of every required approval field and single-use nonce. Items 9–11 require redacted errors/audit/journal, zeroized purpose-separated keys with constant-time verification, deterministic JCS bytes, and typed pre/post-dispatch panic containment. Item 5's MCP `isError` mapping is unchanged. Item 12's prohibited guarantees remain unclaimed. Tests must assert zero target calls for invalid, denied, awaiting, expired, replayed, and guard-blocked cases.

**ADR impact.** Required: approval-token byte format and key derivation; `AWAITING_APPROVAL`/`APPROVAL_EXPIRED` transitions; in-memory pending lifecycle; atomic nonce-use and `DISPATCHING` journal transaction; bounded Python callback/timeout and FFI error mapping; and the public denial-result migration. These are material decisions requiring owner approval and accepted ADR files before apply. The three contract-hash formats, RFC 8785 algorithm, retry certainty rules, DispatchPermit consumption semantics, MCP protocol/error mapping, dependency direction, Rust/Python minimums, and three-platform wheel matrix do not change. Any new dependency must be justified and checked under the existing license/MSRV policy. A C4 component view and Gherkin scenarios are required because this crosses core, binding, Python, and SQLite boundaries.

**Primary risks.** A blocking callback could exhaust workers; a stale or replayed token could authorize a different operation; a crash between nonce use and dispatch could permit replay; policy or approver identity could be forged by model data; or denial/error text could expose secrets. The design must make those failure paths fail closed and test them across Rust, FFI, Python, fault injection, and the three wheel targets.
