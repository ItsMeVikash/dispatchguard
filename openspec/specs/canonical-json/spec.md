# Canonical JSON

## Purpose

Define strict JSON admission and RFC 8785 canonical byte output in the Rust core, with shared Rust/Python conformance evidence. This is a foundation for FR-012; the three production hashes are specified separately.

## Requirements

### Requirement: Strict JSON canonicalization

The Rust core SHALL accept only JSON admitted by the existing strict parser and SHALL return RFC 8785 canonical UTF-8 bytes for accepted input. It SHALL reject duplicate object names at any depth, non-JSON numeric tokens, non-finite numbers, and numeric integers outside the IEEE-754 safe range; a quoted large integer SHALL remain a string.

#### Scenario: Equivalent objects have identical canonical bytes
- **WHEN** two accepted JSON values differ only in object-property order or insignificant whitespace
- **THEN** the core returns identical canonical bytes for both values

#### Scenario: Invalid input is rejected before canonicalization
- **WHEN** input contains a duplicate nested property name or an unsafe numeric integer
- **THEN** the core returns a typed input error and no canonical bytes

#### Scenario: Large integer represented as a string
- **WHEN** the input is the JSON string `"9007199254740992"`
- **THEN** the core returns the same JSON string as canonical UTF-8 bytes

### Requirement: RFC 8785 serialization

The core SHALL serialize strings and finite numbers according to RFC 8785 and SHALL recursively sort object properties by UTF-16 code units. Array order SHALL be retained.

#### Scenario: Property names require UTF-16 ordering
- **WHEN** an object contains property names U+E000 and U+10000
- **THEN** the canonical bytes place U+10000 before U+E000

#### Scenario: Negative zero and number formatting
- **WHEN** accepted input includes negative zero or a number with an equivalent alternate JSON spelling
- **THEN** the core emits the RFC 8785 number spelling, including `0` for negative zero

#### Scenario: Nested objects and arrays
- **WHEN** accepted input contains objects nested inside arrays
- **THEN** every object is sorted recursively and array element order is unchanged

### Requirement: Cross-language conformance evidence

The test-only Python reference and Rust core SHALL produce byte-identical canonical output for shared vectors, including RFC 8785 examples and security-relevant edge cases. The vectors SHALL be stored under `tests/conformance/vectors/` and SHALL be checked independently by both implementations. The Python reference SHALL NOT be shipped as a runtime fallback.

#### Scenario: Shared vectors agree
- **WHEN** Rust and the Python reference process each accepted shared vector
- **THEN** both outputs exactly equal the vector's expected UTF-8 bytes

#### Scenario: Shared rejection vectors agree
- **WHEN** Rust and the Python reference process each rejected shared vector
- **THEN** both reject it without producing canonical bytes

### Requirement: Input data remains outside diagnostics

Canonicalization errors SHALL NOT include raw input, credentials, or argument values in error messages, logs, journal rows, or audit events.

#### Scenario: Invalid input contains a canary secret
- **WHEN** canonicalization rejects input containing a canary secret
- **THEN** its error contains no canary bytes and no dispatch occurs
