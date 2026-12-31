# Public Invocation Contract

## Purpose

Specify trusted host context and core-owned public invocation result fields without weakening dispatch safety.

## Requirements

### Requirement: Trusted host correlation context is available without becoming authority

The public host context SHALL accept an optional `correlation_id` while retaining existing construction. The Rust core SHALL receive it through PyO3 and SHALL make it available to trusted policy callbacks. The field SHALL NOT grant principal, agent, tenant, approval, idempotency, or dispatch authority and SHALL NOT appear in model output, journal rows, audit events, approval token binding, or idempotency keys.

#### Scenario: Existing host call remains valid
- **GIVEN** a host constructs context with principal, agent, and tenant only
- **WHEN** it invokes a registered callable
- **THEN** the invocation follows the same authorization and result path with no correlation ID required

#### Scenario: Trusted correlation reaches policy
- **GIVEN** a host supplies a correlation ID in its trusted context
- **WHEN** the policy callback evaluates a valid invocation
- **THEN** the callback receives that ID without treating it as identity or approval

#### Scenario: Spoofed correlation grants no authority
- **GIVEN** a model argument contains a principal, tenant, or correlation value different from host context
- **WHEN** the model requests a guarded tool
- **THEN** the core authorizes using trusted host identity and the spoofed values grant no authority

#### Scenario: Correlation cannot alter approval or idempotency binding
- **GIVEN** an approval token or provider key is bound to a trusted invocation
- **WHEN** only its correlation ID differs on a later host call
- **THEN** the token and key derivations do not use that field and no dispatch permission is gained from the change

#### Scenario: Correlation canary stays private
- **GIVEN** a trusted correlation ID contains a canary string
- **WHEN** the invocation is denied or finishes
- **THEN** the canary is absent from the model result, audit events, journal rows, logs, and returned errors

### Requirement: Host results expose core-owned certainty and evidence directly

The core result, native result, and Python `InvocationResult` SHALL expose direct `outcome_certainty`, redacted `evidence`, `error`, and `audit_event_id` fields without removing existing fields. `outcome_certainty` SHALL be `CONFIRMED_SUCCESS` for `SUCCEEDED`, `REPORTED_FAILURE` for `FAILED_REPORTED`, `UNKNOWN` for `UNKNOWN_AFTER_DISPATCH` or `CANCELLED_AFTER_DISPATCH`, `CONFIRMED_NO_EFFECT` only when no target dispatch is proven, and absent for nonterminal states. `REPORTED_FAILURE` SHALL NOT imply definite no-effect when `effect_uncertain=true`. Evidence SHALL be a core redacted code or absent, never raw provider data. An audit event ID SHALL identify the constructed event without claiming downstream delivery.

#### Scenario: Successful action has withheld output
- **WHEN** an action succeeds but its output exceeds the model cap
- **THEN** the host result is `SUCCEEDED` with `outcome_certainty=CONFIRMED_SUCCESS`, `output_withheld=true`, and no truncated raw output

#### Scenario: Proven pre-dispatch failure has no effect
- **WHEN** a request is proven local before any write, or the server proves protocol rejection before processing
- **THEN** the host result has `outcome_certainty=CONFIRMED_NO_EFFECT` and redacted `PROVEN_LOCAL` or `SERVER_REJECTED` evidence

#### Scenario: Reported remote failure may have acted
- **GIVEN** an effectful tool has unknown failure semantics
- **WHEN** MCP reports `isError` or the callable reports failure after dispatch
- **THEN** the result stays `FAILED_REPORTED` with `outcome_certainty=REPORTED_FAILURE`, `effect_uncertain=true`, and a core-owned no-retry decision

#### Scenario: Lost response remains unknown
- **GIVEN** an effectful request may have reached its target
- **WHEN** the response is lost or the deadline expires
- **THEN** the result and redacted audit stay unknown, with `unknown=true` and `outcome_certainty=UNKNOWN`, rather than recording a plain failure

#### Scenario: Local cancellation after dispatch remains unknown
- **GIVEN** an effectful request may have reached its target
- **WHEN** the caller cancels locally
- **THEN** the host result has `CANCELLED_AFTER_DISPATCH`, `unknown=true`, and `outcome_certainty=UNKNOWN`

#### Scenario: Approval has no completed outcome
- **WHEN** policy requires approval before dispatch
- **THEN** the result is `AWAITING_APPROVAL`, `outcome_certainty` is absent, and the target invocation count is zero

#### Scenario: Audit ID does not imply delivery
- **WHEN** the core constructs an audit event but downstream delivery is degraded
- **THEN** the host can read `audit_event_id` while audit health still reports the delivery problem

### Requirement: Normalized result errors are redacted observations

For classified execution or validation errors, the core SHALL provide an immutable normalized error with a documented category and existing stable reason code; otherwise `error` SHALL be absent. Categories SHALL come from the closed vocabulary `InvalidInput`, `LocalExecutionError`, `Timeout`, `TransportLost`, `RemoteToolError`, `OutputUnavailable`, `InternalError`, and `Other`. An unrecognized safe code SHALL use `Other` pending API review. An error SHALL describe observed failure evidence without changing state, certainty, effect uncertainty, retry, or guard behavior. Raw arguments, provider output, exception text, and credentials SHALL NOT appear in error fields.

#### Scenario: Timeout observation accompanies unknown effect
- **GIVEN** an effectful action may have been dispatched
- **WHEN** its response times out
- **THEN** its redacted error category is `Timeout` while `outcome_certainty=UNKNOWN` and the unresolved-action guard remains active

#### Scenario: Remote error is reported without an effect claim
- **WHEN** an MCP tool returns `isError`
- **THEN** the error category is `RemoteToolError`, the state is `FAILED_REPORTED`, and the category alone does not prove no effect

#### Scenario: Denial is a decision rather than an execution error
- **WHEN** policy denies an invocation or an unresolved action blocks it
- **THEN** `error` is absent, the state and reason code explain the decision, and the target invocation count is zero

#### Scenario: Unknown safe error code uses a redacted fallback
- **WHEN** a new safe reason code has no reviewed category mapping
- **THEN** the core returns `Other` without exposing raw text or changing outcome certainty

#### Scenario: Error canary is withheld
- **GIVEN** an exception or provider payload contains a canary credential
- **WHEN** the runtime returns a result or raises a typed API error
- **THEN** the canary is absent from result fields, audit events, journal rows, logs, and error messages

### Requirement: New fields preserve core dispatch and replay controls

Adding public context and result fields SHALL NOT change the core's final authorization, `DISPATCHING` durability, single-use permit, approval binding, retry semantics, unresolved-action guard, or deterministic contract hashes. Unknown effect classification SHALL remain effectful. A blocked, invalid, denied, or awaiting invocation SHALL never reach a target.

#### Scenario: Journal cannot record dispatch
- **GIVEN** an effectful invocation has passed validation and policy
- **WHEN** the journal is locked, full, or read-only before `DISPATCHING` commits
- **THEN** no permit is issued, the result is redacted, and the target invocation count is zero

#### Scenario: Invalid arguments cannot reach the target
- **WHEN** an invocation has invalid arguments
- **THEN** it returns `REJECTED_INVALID` with `CONFIRMED_NO_EFFECT`, a redacted invalid-input error, and target invocation count zero

#### Scenario: Permit precedes target write
- **WHEN** an authorized effectful call proceeds
- **THEN** `DISPATCHING` is durable before the first target write and only a matching single-use core permit authorizes dispatch

#### Scenario: Missing or consumed permit cannot dispatch
- **WHEN** an adapter tries to dispatch or finalize without an active matching permit
- **THEN** the core refuses it and the target invocation count is zero

#### Scenario: Reworded replay is blocked
- **GIVEN** an effectful call ended with unknown outcome or uncertain reported failure
- **WHEN** the model makes a new same-tenant, same-tool, same-scope call with reworded arguments
- **THEN** the unresolved-action guard denies it before target invocation until authenticated resolution, with target count zero

#### Scenario: Unresolved actions remain tenant-isolated
- **GIVEN** tenant A has an unresolved action for one tool and scope
- **WHEN** tenant A and authorized tenant B each call that tool and scope
- **THEN** tenant A's call reaches no target while tenant B's call follows its own policy and journal records

#### Scenario: Unclassified tool is treated as effectful
- **GIVEN** a tool has `effect=UNKNOWN` and an ambiguous outcome
- **WHEN** a new call targets the same tenant, tool, and scope
- **THEN** the guard blocks dispatch and the target invocation count remains zero

#### Scenario: Authorization is checked at dispatch
- **GIVEN** a caller lacks final policy authorization or the policy cannot be evaluated
- **WHEN** the call reaches the dispatch boundary
- **THEN** the core denies by default without issuing a permit and the target invocation count is zero

#### Scenario: Bound approval cannot be reused or altered
- **GIVEN** a host received an approval request before dispatch
- **WHEN** a token is replayed, expired, used with modified arguments, or submitted for a different tenant or principal
- **THEN** no target is invoked and the token grants no dispatch authority

#### Scenario: Deadline expires before dispatch
- **WHEN** a trusted invocation deadline expires before `DISPATCHING` commits
- **THEN** the result is a redacted pre-dispatch deadline outcome with `CONFIRMED_NO_EFFECT` and target invocation count zero

#### Scenario: Caller cancels before dispatch
- **WHEN** the host cancels an invocation still awaiting admission
- **THEN** it returns `CANCELLED_PRE_DISPATCH` with `CONFIRMED_NO_EFFECT` and target invocation count zero

#### Scenario: Queue is full before dispatch
- **GIVEN** bounded active and waiting capacity is exhausted
- **WHEN** another invocation arrives
- **THEN** it receives a redacted pre-dispatch overload result and target invocation count zero

#### Scenario: Crash after dispatch remains guarded
- **GIVEN** `DISPATCHING` was durably recorded for an effectful call
- **WHEN** the process is killed before a definitive result and restarts
- **THEN** recovery preserves an unknown outcome and a new matching call reaches no target until authenticated resolution

#### Scenario: Canonical hashes remain deterministic
- **WHEN** the same contract is canonicalized across key order, Rust, and the Python reference on claimed platforms
- **THEN** its three hashes remain byte-identical and correlation ID does not enter their inputs

#### Scenario: Model output remains fixed and redacted
- **WHEN** a guarded Pydantic tool returns any new host result fields
- **THEN** the model sees only the existing bounded state, uncertainty, no-retry, message, and permitted value fields
