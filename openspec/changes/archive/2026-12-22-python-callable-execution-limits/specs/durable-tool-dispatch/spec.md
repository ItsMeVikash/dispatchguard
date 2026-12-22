## ADDED Requirements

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
