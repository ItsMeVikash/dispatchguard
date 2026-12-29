## ADDED Requirements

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
