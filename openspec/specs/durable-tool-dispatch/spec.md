# Durable tool dispatch

## Purpose

Specify the walking-skeleton authorization, durable dispatch, outcome certainty, replay guard, recovery, and redaction behavior.

## Requirements

### Requirement: Dispatch requires trusted authorization and a durable permit
The core SHALL derive identity and effect classification from trusted host registration and context, SHALL treat an unclassified effect as effectful, and SHALL evaluate the trusted allowlist, current policy, and unresolved-action guard immediately before dispatch. A `REQUIRE_APPROVAL` decision SHALL pause before dispatch; only a bound valid token may resume it. A denial SHALL return a redacted `DENIED` result. It SHALL deny dispatch if either check cannot be completed. It SHALL durably record `DISPATCHING` before issuing an opaque, invocation-bound, single-use `DispatchPermit`. The callable adapter SHALL NOT invoke the target without that permit.

#### Scenario: Policy denies a valid call
- **WHEN** a valid call is denied by the trusted policy
- **THEN** its state is `DENIED` and the callable invocation count is zero

#### Scenario: Policy cannot be evaluated
- **WHEN** the policy check fails or times out before dispatch
- **THEN** the call is denied and the callable invocation count is zero

#### Scenario: Model supplies a different identity
- **WHEN** arguments contain a principal or tenant value different from trusted host context
- **THEN** authorization uses the host context and the argument value grants no authority

#### Scenario: Journal commit fails
- **WHEN** the durable `DISPATCHING` write fails for an effectful call
- **THEN** no permit is issued and the callable invocation count is zero

#### Scenario: Dispatch ordering
- **WHEN** an effectful callable is invoked
- **THEN** its `DISPATCHING` record was durably committed before invocation began

#### Scenario: Adapter has no permit
- **WHEN** an adapter attempts to invoke or finalize a call without its permit
- **THEN** the core refuses the operation and the target invocation count is zero

#### Scenario: Permit is reused or belongs to another invocation
- **WHEN** an adapter presents a consumed permit or a permit bound to another invocation
- **THEN** the core refuses the operation and no second target invocation occurs

#### Scenario: Awaiting approval has no dispatch
- **WHEN** a valid call requires approval and no token has been verified
- **THEN** it remains `AWAITING_APPROVAL`, no `DISPATCHING` row or permit exists, and the target invocation count is zero

#### Scenario: Approval and dispatch share a durable boundary
- **WHEN** a valid token resumes an authorized effectful call
- **THEN** nonce use and `DISPATCHING` are durably committed before the first target action

### Requirement: Execution states preserve certainty

The core SHALL enforce legal state transitions through one transition function. It SHALL move invalid invocations from `CREATED` to terminal `REJECTED_INVALID` before policy or dispatch, returning a redacted result with no dispatch journal row or permit. It SHALL permit `VALIDATED → AWAITING_APPROVAL`, pre-dispatch `AWAITING_APPROVAL → DENIED` or `APPROVAL_EXPIRED`, and `AWAITING_APPROVAL → DISPATCHING` only after bound approval and a durable journal commit. It SHALL report `UNKNOWN_AFTER_DISPATCH` with an explicit unknown flag whenever an effectful call may have reached the target but lacks a definitive outcome. It SHALL NOT report such a call as a confirmed failure.

#### Scenario: Response lost after callable begins
- **WHEN** an effectful callable may have acted and its definitive result is lost
- **THEN** the returned state is `UNKNOWN_AFTER_DISPATCH` with the unknown flag and `DENY_RETRY`

#### Scenario: Illegal state transition
- **WHEN** a caller requests a transition that is not in the legal transition table
- **THEN** the core returns a typed error and does not silently change the state

#### Scenario: Invalid request
- **WHEN** an unknown tool, invalid strict JSON, or schema-invalid arguments are submitted
- **THEN** the call returns `REJECTED_INVALID` before policy and dispatch, creates no dispatch journal row or permit, and the callable invocation count is zero

#### Scenario: Rejected request does not weaken later certainty
- **WHEN** an invalid invocation is followed by a separate authorized effectful invocation whose outcome becomes ambiguous
- **THEN** only the invalid invocation is `REJECTED_INVALID`; the later outcome remains `UNKNOWN_AFTER_DISPATCH` with replay blocked under the existing guard

#### Scenario: Approval expires before dispatch
- **WHEN** the pending approval expires before a permit is issued
- **THEN** the state is terminal `APPROVAL_EXPIRED`, the unknown flag is false, and the target invocation count is zero

#### Scenario: Denied approval does not change later uncertainty
- **WHEN** one call is denied before dispatch and a later separate effectful call has an ambiguous outcome
- **THEN** the first remains `DENIED` and the later call remains `UNKNOWN_AFTER_DISPATCH` with replay blocked

### Requirement: Ambiguous effectful calls block replay until authenticated resolution
The core SHALL persist an `UnresolvedAction` keyed by `(tenant_id, tool_id, scope_key)` after an effectful `UNKNOWN_AFTER_DISPATCH`, `CANCELLED_AFTER_DISPATCH`, or `FAILED_REPORTED` with trusted `failure_semantics = UNKNOWN`. The default retry decision SHALL be `DENY_RETRY`. The block SHALL survive restart and SHALL be cleared only through `resolve()` by an authenticated host actor with a recorded outcome of `APPLIED`, `NOT_APPLIED`, or `ABANDONED`.

#### Scenario: Reworded retry is blocked
- **WHEN** an ambiguous effectful call is followed by a differently worded call with the same tenant, tool, and scope key
- **THEN** the later call is `DENIED` with reason `UNRESOLVED_PRIOR_ACTION` and the callable invocation count is zero

#### Scenario: Unclassified tool is effectful
- **WHEN** a tool with effect class `UNKNOWN` has an ambiguous outcome
- **THEN** it receives `DENY_RETRY` and an unresolved-action record blocks the same key

#### Scenario: Reported failure has unknown effect
- **WHEN** an effectful callable reports failure with trusted `failure_semantics = UNKNOWN`
- **THEN** the state is `FAILED_REPORTED`, retry is denied, and an unresolved-action record blocks the same key

#### Scenario: Other tenant remains isolated
- **WHEN** tenant A has an unresolved action and tenant B calls the same tool and scope
- **THEN** tenant A's record does not block tenant B, subject to tenant B's own policy

#### Scenario: Unauthenticated resolution is refused
- **WHEN** a model or unauthenticated caller attempts to resolve an unresolved action
- **THEN** the block remains and a repeat call's target invocation count is zero

#### Scenario: Authenticated actor resolves the block
- **WHEN** an authenticated host actor records a permitted resolution outcome for an unresolved record
- **THEN** the resolution is durable and the matching key is no longer blocked by that record

### Requirement: Restart recovery is conservative
On startup the core SHALL convert every unfinished `DISPATCHING` record to `UNKNOWN_AFTER_DISPATCH` and SHALL create an unresolved-action record for an effectful tool. A failed final-state or guard write SHALL NOT cause the runtime to claim that an effectful call is safe to retry.

#### Scenario: Process dies after dispatch is journaled
- **WHEN** the process is killed with an effectful call left in `DISPATCHING`
- **THEN** restart reports that call as unknown and blocks a matching call before target invocation

#### Scenario: Final journal write fails
- **WHEN** the callable may have acted but final-state persistence fails
- **THEN** the runtime does not return a confirmed safe-to-retry failure and recovery retains a conservative unknown outcome

### Requirement: Persistence and errors exclude secrets
The runtime SHALL omit credentials, tokens, raw arguments, and raw results from journal rows, audit events, logs, and error messages. Any stored argument correlation value SHALL be a keyed HMAC, not a plain hash. The approval nonce ledger SHALL store no token text or raw policy metadata.

#### Scenario: Canary secrets are present in untrusted data
- **WHEN** canary secrets occur in arguments, headers, callable errors, and output
- **THEN** no canary appears in a journal row, audit event, log line, or returned error text

#### Scenario: Approval canaries do not reach durable records
- **WHEN** policy metadata, an approval token, or rejected arguments contain canary secrets
- **THEN** journal rows, audit events, logs, and returned errors contain no canary

### Requirement: Dispatch consumes verified admission before its durable permit

The core SHALL allow a no-permit policy preflight before bounded admission and SHALL repeat current guard, policy, and approval checks immediately before dispatch. It SHALL verify an active admission lease bound to the same invocation and tool, then durably write `DISPATCHING` before issuing a single-use `DispatchPermit`. The preflight decision or an unverified lease SHALL NOT authorize a target call. If journal persistence fails, an effectful tool SHALL fail closed. Approval nonce use and dispatch SHALL remain atomic.

#### Scenario: Preflight does not authorize dispatch
- **WHEN** policy preflight allows a valid call but the call has not acquired a verified lease
- **THEN** no target invocation, `DISPATCHING` row, or permit exists

#### Scenario: Policy changes while queued
- **WHEN** preflight allows a call but current policy denies at the final check
- **THEN** the result is `DENIED`, no dispatch row or permit exists, and the target invocation count is zero

#### Scenario: Direct native call lacks admission
- **WHEN** a native caller attempts final dispatch without an active matching lease
- **THEN** the core refuses a permit and the target invocation count is zero

#### Scenario: Journal write still precedes target action
- **WHEN** a leased, authorized effectful call reaches the callable adapter
- **THEN** its `DISPATCHING` record was committed before the target's first action

#### Scenario: Journal failure remains fail closed
- **WHEN** a leased effectful call encounters a locked, full, or read-only journal before `DISPATCHING` commits
- **THEN** no permit is issued, the target invocation count is zero, and the error is typed and redacted

### Requirement: Post-dispatch cancellation retains outcome uncertainty and guard

The core SHALL accept legal cancellation and deadline outcomes through its state transition function. It SHALL keep `UNKNOWN_AFTER_DISPATCH` and `CANCELLED_AFTER_DISPATCH` distinct from reported failure, set their unknown flag, and preserve the effectful unresolved-action guard and default `DENY_RETRY`. It SHALL refuse finalization without a consumed matching permit and SHALL retain conservative recovery for unfinished `DISPATCHING` rows.

#### Scenario: Cancelled effectful call blocks replay
- **WHEN** a caller cancels an effectful invocation after durable dispatch and repeats it with different wording in the same tenant, tool, and scope
- **THEN** the first result is `CANCELLED_AFTER_DISPATCH` with `unknown=true`, and the second is denied before target invocation until authenticated resolution

#### Scenario: Restart after deadline race is conservative
- **WHEN** the process stops after `DISPATCHING` commits and before a definitive callable result
- **THEN** recovery reports `UNKNOWN_AFTER_DISPATCH` and blocks an effectful same-scope invocation

#### Scenario: Permit remains single-use
- **WHEN** an adapter attempts to invoke or finalize twice with the same permit
- **THEN** the core refuses the second action and no second target invocation occurs

### Requirement: MCP attempts extend the durable dispatch boundary
Every MCP tool-call attempt SHALL have a distinct journal attempt identity under its invocation and a single-use core permit. The encrypted pre-dispatch audit event and `DISPATCHING` attempt SHALL commit atomically before that attempt's first request byte. A failed transaction SHALL issue no permit. On restart, each unfinished attempt SHALL recover to `UNKNOWN_AFTER_DISPATCH`; recovery SHALL NOT automatically replay it.

#### Scenario: Second attempt needs a new permit
- **GIVEN** one MCP attempt consumed its permit and Rust authorizes a retry
- **WHEN** the adapter prepares the second attempt
- **THEN** a new audit/dispatch transaction and single-use permit precede its first byte

#### Scenario: Audit and journal commit fails
- **GIVEN** an authorized effectful MCP call
- **WHEN** SQLite refuses the combined audit and dispatch transaction
- **THEN** the adapter sends zero tool-call bytes and no permit is issued

#### Scenario: Crash leaves a pending attempt
- **GIVEN** an effectful MCP attempt remained in `DISPATCHING`
- **WHEN** the process restarts
- **THEN** it becomes unknown, the same tenant/tool/scope is guarded, and no automatic retry runs

### Requirement: Existing approval and authorization boundaries apply to MCP
The core SHALL recheck trusted policy, approval token, admission lease, unresolved-action guard, and current drift pin immediately before each MCP attempt. An approval token SHALL remain single-use and bound to the same principal, agent, tenant, arguments, three hashes, policy version, and nonce. No adapter SHALL dispatch or finalize without its matching permit.

#### Scenario: Approval token is replayed
- **GIVEN** a token already used by one invocation
- **WHEN** an MCP call presents it again
- **THEN** the core denies dispatch and the MCP target invocation count is zero

#### Scenario: Approval bindings change
- **GIVEN** an approval token for one principal, tenant, and argument hash
- **WHEN** a different principal, tenant, or argument set tries to resume
- **THEN** the core denies dispatch and the MCP target invocation count is zero

#### Scenario: Approval expires
- **GIVEN** an expired bound approval
- **WHEN** the host resumes the MCP invocation
- **THEN** the result is `APPROVAL_EXPIRED` and the MCP target invocation count is zero

#### Scenario: Permit is absent or consumed
- **GIVEN** an adapter with no active matching permit
- **WHEN** it attempts tool dispatch or finalization
- **THEN** the core refuses it and the target invocation count is zero

### Requirement: Core results carry model-safe ambiguity and retry metadata

For framework use the core SHALL expose an explicit effect-uncertainty flag, a core-owned `do_not_retry` value, and a fixed, redacted model message. An effectful `UNKNOWN_AFTER_DISPATCH`, `CANCELLED_AFTER_DISPATCH`, or `FAILED_REPORTED` with unknown failure semantics SHALL remain distinguishable from confirmed failure and SHALL block new invocations for the same `(tenant_id, tool_id, scope_key)` until authenticated resolution. A framework result or a missing unresolved-record ID SHALL NOT relax that guard. Existing same-invocation MCP retry remains governed solely by the core and ADR-0016.

#### Scenario: Unknown result reaches the framework
- **WHEN** an effectful call may have acted without a definitive response
- **THEN** the result keeps `unknown=true`, `effect_uncertain=true`, `do_not_retry=true`, and a redacted escalation message

#### Scenario: Reported failure may have had an effect
- **WHEN** an effectful callable or MCP tool reports failure under unknown failure semantics
- **THEN** the result stays `FAILED_REPORTED` with `effect_uncertain=true`, and a new same-scope call is denied before target invocation

#### Scenario: Framework repeats the call after restart
- **WHEN** the process restarts after an effectful `DISPATCHING` record and a framework makes a matching new call
- **THEN** recovery preserves unknown and the new target invocation count is zero until authenticated resolution

#### Scenario: Model message excludes sensitive material
- **WHEN** untrusted arguments and target errors contain canary secrets
- **THEN** the model message contains only fixed redacted text and no canary, credential, or journal identifier
