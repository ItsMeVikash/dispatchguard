# Argument schema validation

## Purpose

Define bounded, offline Draft 2020-12 validation for trusted tool schemas and invocation arguments.

## Requirements

### Requirement: Invocation arguments are validated before execution decisions

The Rust core SHALL validate strict JSON arguments against the registered Draft 2020-12 `input_schema` before trusted scope computation, policy evaluation, journal dispatch, or permit issuance. The same core check SHALL apply to every invocation entry point. Valid arguments SHALL continue through the existing authorization, guard, and dispatch path. Invalid arguments, unknown tools, and input-limit failures SHALL produce a terminal `REJECTED_INVALID` result with `unknown=false`, `DENY_RETRY`, a stable redacted `INVALID_INVOCATION` reason, and zero target invocations. No rejected call SHALL create a SQLite dispatch row.

#### Scenario: Valid arguments reach the callable
- **WHEN** an authorized caller invokes a registered tool with arguments satisfying its schema
- **THEN** the existing policy and guard checks run before the callable is invoked through a durable permit

#### Scenario: Missing required property
- **WHEN** a caller omits a property required by the tool's input schema
- **THEN** the result is `REJECTED_INVALID` with `INVALID_INVOCATION`, and the target invocation count is zero

#### Scenario: Type or range mismatch
- **WHEN** a caller supplies a value of the wrong type or outside an asserted schema range
- **THEN** the result is `REJECTED_INVALID` with `INVALID_INVOCATION`, and the target invocation count is zero

#### Scenario: Local reference controls arguments
- **WHEN** an input schema uses a local `$ref` into `$defs` and an argument violates that referenced rule
- **THEN** the result is `REJECTED_INVALID` and the target invocation count is zero

#### Scenario: Unknown tool or malformed strict JSON
- **WHEN** an invocation names no registered tool or supplies invalid strict JSON
- **THEN** the result is `REJECTED_INVALID` with the same redacted reason and the target invocation count is zero

#### Scenario: Scope callback receives only validated arguments
- **WHEN** an invocation's arguments fail the registered schema
- **THEN** its trusted scope callback is not called and the target invocation count is zero

#### Scenario: Trusted scope callback fails after validation
- **WHEN** valid arguments reach a trusted scope callback that raises or returns an invalid key
- **THEN** a redacted typed host error is raised and the target invocation count is zero

#### Scenario: Invalid input does not reveal a canary
- **WHEN** an invalid argument contains a canary secret
- **THEN** the result, audit event, journal, log, and error text contain no canary, and the target invocation count is zero

### Requirement: Validation remains bounded and deterministic

Registration and invocation SHALL enforce documented, measured size and nesting limits before expensive schema compilation or argument validation. The core SHALL use compiled offline validators and linear-time regular expressions. Limit failures SHALL fail closed with redacted errors at registration or a `REJECTED_INVALID` result at invocation. `format` SHALL remain an annotation and SHALL NOT authorize an action by itself.

#### Scenario: Schema exceeds a configured bound
- **WHEN** a trusted host registers a schema beyond the documented size or depth limit
- **THEN** registration fails with a typed redacted error and no tool is registered

#### Scenario: Arguments exceed a configured bound
- **WHEN** a caller submits arguments beyond the documented size or depth limit
- **THEN** the result is `REJECTED_INVALID` and the target invocation count is zero

#### Scenario: Format is only an annotation
- **WHEN** a schema contains `format: "email"` without an asserted constraint and an otherwise valid string is supplied
- **THEN** `format` alone does not reject or authorize the invocation

#### Scenario: Validation cannot bypass dispatch safeguards
- **WHEN** valid arguments are supplied but trusted policy denies or an unresolved effectful action blocks the scope
- **THEN** the result remains denied under existing rules and the target invocation count is zero

### Requirement: Framework raw JSON receives core strict validation before lossy parsing

When Pydantic exposes raw tool-call JSON, a guarded hook SHALL submit it to Rust strict-JSON validation before conversion to a dict can lose duplicate keys or numeric precision. Invalid raw JSON SHALL fail closed before policy, dispatch, or permit issuance, with zero target invocations. This hook SHALL not replace the existing core contract-schema validation on `Runtime.invoke`. When a provider supplies only parsed arguments, the adapter SHALL document the unavailable original-byte check and SHALL still route every executable parsed call through Runtime's validation and permit boundary.

#### Scenario: Raw arguments contain duplicate keys
- **WHEN** a model tool call exposes raw JSON with the same key twice
- **THEN** Rust rejects it before execution and the target invocation count is zero

#### Scenario: Raw arguments contain an unsafe integer
- **WHEN** exposed raw JSON contains an integer outside the IEEE-754 safe range as a number
- **THEN** Rust rejects it before execution and the target invocation count is zero

#### Scenario: A provider supplies only parsed arguments
- **WHEN** Pydantic supplies a parsed argument dict and no raw JSON
- **THEN** the original byte form is not claimed as verified, and every executable call still passes current core schema, policy, journal, and permit checks

#### Scenario: Framework syntax rejection comes before the hook
- **WHEN** Pydantic rejects malformed tool-call syntax before the hook receives arguments
- **THEN** the adapter performs no target invocation and does not claim a core validation result
