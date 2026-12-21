## MODIFIED Requirements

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

### Requirement: Persistence and errors exclude secrets
The runtime SHALL omit credentials, tokens, raw arguments, and raw results from journal rows, audit events, logs, and error messages. Any stored argument correlation value SHALL be a keyed HMAC, not a plain hash. The approval nonce ledger SHALL store no token text or raw policy metadata.

#### Scenario: Canary secrets are present in untrusted data
- **WHEN** canary secrets occur in arguments, headers, callable errors, and output
- **THEN** no canary appears in a journal row, audit event, log line, or returned error text

#### Scenario: Approval canaries do not reach durable records
- **WHEN** policy metadata, an approval token, or rejected arguments contain canary secrets
- **THEN** journal rows, audit events, logs, and returned errors contain no canary
