# Trusted policy and approval

## Purpose

Define fail-closed policy evaluation and bound, single-use approval before dispatch.

## Requirements

### Requirement: Trusted policy decides immediately before dispatch

The Rust core SHALL evaluate the trusted principal allowlist as a hard ceiling and a registered policy evaluator on core-validated arguments and trusted context immediately before any dispatch. The policy evaluator SHALL return only `ALLOW`, `DENY`, or `REQUIRE_APPROVAL`. A timeout, exception, invalid decision, unavailable evaluator, or exhausted bounded callback capacity SHALL deny by default with a redacted result. No policy callback result received after its timeout SHALL issue a permit. The unresolved-action guard SHALL be checked before policy work and again at the durable dispatch boundary. No model argument or tool annotation SHALL supply identity, policy version, or approval authority.

#### Scenario: Allowed request reaches dispatch
- **WHEN** an allowlisted principal submits valid arguments and current policy returns `ALLOW`
- **THEN** the core checks the guard, durably records `DISPATCHING`, and only then issues one permit for the target

#### Scenario: Principal outside the allowlist
- **WHEN** policy would allow a principal outside the trusted tool allowlist
- **THEN** the result is `DENIED` and the policy callback and target invocation counts are zero

#### Scenario: Policy explicitly denies
- **WHEN** an allowlisted principal submits valid arguments and current policy returns `DENY`
- **THEN** the result is redacted `DENIED`, no dispatch row or permit exists, and the target invocation count is zero

#### Scenario: Policy requires approval
- **WHEN** current policy returns `REQUIRE_APPROVAL` for a valid unblocked request
- **THEN** the result is `AWAITING_APPROVAL` with a redacted approval request, no dispatch row or permit, and zero target invocations

#### Scenario: Callback fails closed
- **WHEN** a policy callback raises, times out, returns an invalid decision, or has no available bounded worker
- **THEN** the result is redacted `DENIED` and the target invocation count is zero

#### Scenario: Timed-out callback completes later
- **WHEN** a callback completes after its policy timeout
- **THEN** its late decision cannot change the denied result or cause any target invocation

#### Scenario: Invalid arguments never reach policy
- **WHEN** invocation arguments fail the registered schema or strict-JSON limits
- **THEN** the result is `REJECTED_INVALID`, and policy callback and target invocation counts are zero

#### Scenario: Guard block precedes policy
- **WHEN** an unresolved effectful action blocks the tenant, tool, and scope
- **THEN** the new call is `DENIED` before policy or dispatch, and the target invocation count is zero

#### Scenario: Unclassified effect retains its guard
- **WHEN** a tool with effect `UNKNOWN` has an ambiguous prior outcome and policy would allow another call to the same key
- **THEN** the unresolved-action guard denies the new call with zero target invocations

### Requirement: Approval tokens bind one authenticated pending invocation

The core SHALL hold pending approvals only in memory and SHALL return a redacted immutable `ApprovalRequest` without raw arguments or token text. The host SHALL authenticate the approver before calling `issue_approval`; the core SHALL enforce trusted per-tool, tenant-scoped approver rules. A signed token SHALL bind invocation ID, tool ID, principal, agent, tenant, canonical-argument HMAC, all three contract hashes, policy version, approver, issued/expiry times, and nonce using the versioned JCS/HMAC format in ADR-0012. Keys SHALL stay in zeroized Rust memory, purpose-separated and verified in constant time. Pending approvals SHALL not survive a restart.

#### Scenario: Authorized approver receives a bound token
- **WHEN** an authenticated approver allowed for the pending tool and tenant approves before expiry
- **THEN** Rust issues a token bound to that pending request and no target invocation occurs yet

#### Scenario: Unauthorized approver is rejected
- **WHEN** an approver is not allowed for the pending tool and tenant
- **THEN** no token is issued and the target invocation count remains zero

#### Scenario: Approval request is redacted
- **WHEN** arguments, metadata, and callback error text contain canary secrets and policy requires approval
- **THEN** the approval request, audit events, journal rows, logs, and errors contain no canary or raw token, and the target invocation count is zero

#### Scenario: Reordered equivalent arguments have the same binding
- **WHEN** equivalent validated JSON arguments differ only in object key order
- **THEN** their canonical-argument HMAC bytes match across Rust, the test-only Python reference, and supported wheel platforms

#### Scenario: Pending request is lost on restart
- **WHEN** the runtime restarts after issuing an approval request but before dispatch
- **THEN** its old token cannot resume, no target invocation occurs, and the host must request approval again

### Requirement: Resume verifies approval and consumes it once before dispatch

`resume()` SHALL require the host to resubmit the original arguments and trusted context. The core SHALL revalidate arguments, recompute the canonical-argument HMAC, verify every token binding and current contract hash and policy version, rerun policy, and recheck the unresolved-action guard. A token SHALL remain mandatory for a pending request even if policy now returns `ALLOW`; a current `DENY` or guard block SHALL terminate pending. The core SHALL atomically record unique nonce use and durable `DISPATCHING` before issuing a single-use permit. An expired authenticated pending request SHALL return `APPROVAL_EXPIRED`; other invalid approvals SHALL return redacted `DENIED` with `INVALID_APPROVAL`. No failed resume SHALL invoke the target.

#### Scenario: Approved request resumes once
- **WHEN** a pending request is resumed before expiry with its valid token, original arguments, and trusted context
- **THEN** exactly one durable dispatch and one target invocation can occur through a single-use permit

#### Scenario: Token replay is denied
- **WHEN** the same approval token is used again after a successful resume
- **THEN** the result is `DENIED` with `INVALID_APPROVAL` and no second target invocation occurs

#### Scenario: Concurrent double resume is denied
- **WHEN** two callers simultaneously resume the same pending request with the same token
- **THEN** at most one receives a permit and the target invocation count is at most one

#### Scenario: Modified arguments are denied
- **WHEN** the host resubmits different validated arguments with a previously issued token
- **THEN** the result is `DENIED` with `INVALID_APPROVAL`, no permit is issued, and the target invocation count is zero

#### Scenario: Cross-principal or cross-tenant token is denied
- **WHEN** a token is presented with a different principal, agent, or tenant than its pending request
- **THEN** the result is `DENIED` with `INVALID_APPROVAL`, and the target invocation count is zero

#### Scenario: Expired approval is terminal
- **WHEN** a pending request or its token has expired before resume
- **THEN** the result is `APPROVAL_EXPIRED`, no dispatch row or permit is created, and the target invocation count is zero

#### Scenario: Current policy denies
- **WHEN** policy returns `DENY` on resume for a previously approved pending request
- **THEN** the result is `DENIED`, pending approval is invalidated, and the target invocation count is zero

#### Scenario: Current policy allows but token is missing
- **WHEN** policy now returns `ALLOW` but resume lacks the pending request's valid token
- **THEN** the result is `DENIED` with `INVALID_APPROVAL`, and the target invocation count is zero

#### Scenario: Contract or policy changed
- **WHEN** any of the three contract hashes or the registered policy version changes before resume
- **THEN** the old token is denied and the target invocation count is zero

#### Scenario: New unresolved action blocks resume
- **WHEN** an unresolved effectful action for the same tenant, tool, and scope appears before resume
- **THEN** the result is `DENIED`, pending approval is invalidated, and the target invocation count is zero

#### Scenario: Journal cannot commit approval dispatch
- **WHEN** SQLite is locked, full, or unable to commit nonce use with `DISPATCHING`
- **THEN** neither write is committed, no permit is issued, and the target invocation count is zero

#### Scenario: Process dies after approved dispatch is journaled
- **WHEN** the process dies after the atomic nonce and `DISPATCHING` commit for an effectful call but before a definitive result
- **THEN** recovery reports `UNKNOWN_AFTER_DISPATCH` and blocks replay of the same tenant, tool, and scope until authorized resolution

#### Scenario: Ambiguous approved outcome remains unknown
- **WHEN** an approved effectful target may have acted but its definitive response is lost
- **THEN** the result retains `UNKNOWN_AFTER_DISPATCH` with its unknown flag and unsafe retry remains denied

#### Scenario: Reported MCP error remains reported failure
- **WHEN** a future MCP adapter receives `isError` after an approved dispatch
- **THEN** the adapter evidence remains `FAILED_REPORTED`, never proof of no effect, under the existing outcome rule

#### Scenario: No permit means no adapter dispatch
- **WHEN** an adapter attempts to run an awaiting, denied, expired, or invalidly resumed invocation without a core-issued permit
- **THEN** the core refuses the operation and the adapter or target invocation count is zero

### Requirement: Approval and policy remain current across callable admission

A preflight policy decision SHALL never replace the final core authorization check. The core SHALL recheck the trusted principal allowlist, unresolved-action guard, current policy, and approval binding after admission and immediately before durable dispatch. Pending approval SHALL hold no callable slot. `resume()` SHALL use a fresh deadline and obtain a new admission lease before atomic nonce use and `DISPATCHING`; invalid, expired, replayed, cross-tenant, or modified-argument tokens SHALL issue no permit or target call.

#### Scenario: Approval waits without capacity
- **WHEN** a valid call requires approval and the host has not resumed it
- **THEN** the result is `AWAITING_APPROVAL` with no dispatch row, permit, admission slot, or target invocation

#### Scenario: Approved resume enters new admission
- **WHEN** a valid pending request is resumed with its bound token, original arguments, trusted context, and fresh deadline
- **THEN** it acquires capacity before the core atomically uses the nonce and writes `DISPATCHING`

#### Scenario: Approval token cannot bypass final policy
- **WHEN** a valid pending token reaches the final check after current policy changes to `DENY`
- **THEN** the result is `DENIED`, pending approval terminates, and the target invocation count is zero

#### Scenario: Final policy newly requires approval
- **WHEN** preflight allowed a call but current policy returns `REQUIRE_APPROVAL` after the call acquires an admission lease
- **THEN** the result is `AWAITING_APPROVAL`, the lease is released, and no dispatch row, permit, or target invocation exists

#### Scenario: Replayed or modified token cannot queue a target
- **WHEN** a replayed token or token with modified arguments is submitted to `resume()`
- **THEN** the result is redacted `DENIED` with `INVALID_APPROVAL`, and no target invocation occurs

#### Scenario: Cross-tenant token cannot enter dispatch
- **WHEN** a token is presented under a different tenant or principal than its pending request
- **THEN** the result is redacted `DENIED`, no permit is issued, and the target invocation count is zero
