## ADDED Requirements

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
