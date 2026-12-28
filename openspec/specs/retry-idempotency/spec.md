# Retry Idempotency

## Purpose

Specify trusted provider idempotency keys and core-authorized bounded retry decisions.

## Requirements

### Requirement: Rust derives and binds provider idempotency keys
The core SHALL derive a purpose-separated idempotency key from trusted tenant, principal, tool, and host intent. When intent is absent it SHALL use the documented session/tool/JCS-arguments fallback. It SHALL reject the same key with different canonical arguments before dispatch and SHALL inject a key only through a trusted contract-declared HEADER, META, or ARGUMENT mode. MCP tools SHALL default to no provider guarantee.

#### Scenario: Equivalent JSON arguments reuse a key
- **GIVEN** the same trusted intent and semantically identical arguments with different object-key order
- **WHEN** the runtime prepares a permitted retry
- **THEN** the provider receives the identical idempotency key on both attempts

#### Scenario: Same key is reused for changed arguments
- **GIVEN** a key already bound to canonical arguments
- **WHEN** a caller submits different arguments under that intent
- **THEN** the call is rejected before dispatch and the MCP target invocation count is zero

#### Scenario: Model supplies an intent field
- **GIVEN** a trusted host context with one intent ID
- **WHEN** model arguments contain a different intent or idempotency key
- **THEN** Rust uses only trusted context and the model value grants no retry authority

### Requirement: Core authorizes every bounded transport retry
The adapter SHALL submit typed evidence after every attempt and SHALL request a fresh core retry decision and single-use permit before another attempt. An automatic retry SHALL stay within the original absolute deadline, finite host attempt cap, contract retry policy, and provider-enforced window; default automatic allowance is one retry. An effectful ambiguous attempt without provider-enforced same-key protection SHALL be `DENY_RETRY` with an unresolved action. The same-invocation exception SHALL require identical canonical arguments and key, and SHALL NOT allow a new invocation to bypass the guard.

#### Scenario: Ambiguous effectful attempt lacks provider guarantee
- **GIVEN** an effectful MCP call with no provider-enforced guarantee
- **WHEN** its request may have reached the server and the response is lost
- **THEN** the outcome is unknown, no automatic retry occurs, and a new call on the same tenant/tool/scope has zero target invocations

#### Scenario: Provider-enforced same-key attempt is eligible
- **GIVEN** a trusted provider-enforced guarantee with a live window and an unchanged invocation
- **WHEN** the first attempt becomes ambiguous and Rust authorizes one retry
- **THEN** the next attempt uses the same key and fresh durable audit, dispatch record, and permit within the original deadline

#### Scenario: Provider window expires
- **GIVEN** an ambiguous effectful attempt whose provider window has expired
- **WHEN** the adapter requests another attempt
- **THEN** Rust denies retry and the MCP target receives no second request

#### Scenario: New model call tries the same scope
- **GIVEN** an unresolved action from an ambiguous effectful attempt
- **WHEN** the model issues a new invocation with reworded arguments in the same tenant/tool/scope
- **THEN** the guard denies it and the MCP target invocation count for that new call is zero

### Requirement: Retry decisions preserve reported-failure and pre-byte evidence
The core SHALL allow proven pre-byte retries only under the declared retry policy. It SHALL classify MCP `isError` as `FAILED_REPORTED`; effectful `failure_semantics=UNKNOWN` SHALL create an unresolved action and deny default retry. A verified server rejection SHALL retry only for a configured transient cause. An unlisted protocol code SHALL never be treated as proven pre-dispatch.

#### Scenario: Local connection fails before bytes
- **GIVEN** a policy that allows proven pre-dispatch retry
- **WHEN** the SDK proves a connection failure before any tool-call byte
- **THEN** Rust can authorize a bounded retry and no first-attempt target call occurred

#### Scenario: Reported MCP failure has unknown effect
- **GIVEN** an effectful tool with `failure_semantics=UNKNOWN`
- **WHEN** it returns `isError=true`
- **THEN** the state is `FAILED_REPORTED`, default retry is denied, and the scope is guard-blocked

#### Scenario: Protocol error is unlisted
- **GIVEN** a request may have been written
- **WHEN** an error code absent from the verified evidence table is returned
- **THEN** the outcome remains unknown and no unsafe effectful retry is issued
