## MODIFIED Requirements

### Requirement: Trusted explicit contracts are registered atomically

The Rust core SHALL register a developer-owned ToolContract with stable, nonempty `id`, `name`, `source_type`, `source_id`, `contract_version`, and `owner`, and a present strict-JSON `input_schema`. It SHALL accept Draft 2020-12 boolean or object schema roots, an optional output schema, and optional description, title, annotations, structural extensions, metadata, limits, scope identifier, idempotency, and retry policy. It SHALL strictly parse every JSON-bearing field and reject malformed or duplicate-key JSON and unsafe numeric values before registry insertion. It SHALL validate input and optional output schema documents against Draft 2020-12, treating absent `$schema` as that draft and rejecting explicit other dialects. The v1 self-contained safety profile SHALL allow local `$ref`/`$defs` but SHALL reject external network or file references, unknown schema keywords, and regex patterns requiring backtracking. The core SHALL compile and retain the input validator, compute the three contract hashes, keep the trusted principal allowlist separate from contract data, and reject duplicate tool IDs even when their version changes. Registration SHALL be atomic: no target or contract is retained after any validation failure. Trusted registration SHALL optionally attach a Python policy callback with a stable nonempty policy version and per-tool, tenant-scoped approver rules; allowlist-only registrations SHALL retain a built-in version. Policy and approver configuration SHALL remain separate from the three contract-hash field sets.

#### Scenario: Complete callable contract is registered
- **WHEN** a trusted host registers a valid `PYTHON_CALLABLE` contract and a nonempty principal allowlist
- **THEN** registration returns three immutable fingerprints and the tool is available to authorized calls

#### Scenario: Required identity is missing
- **WHEN** a host registers a contract with an empty owner or source ID
- **THEN** registration returns a typed redacted error, no contract is inserted, and the target invocation count is zero

#### Scenario: Duplicate tool ID
- **WHEN** a host registers a second contract under an existing tool ID with a different contract version
- **THEN** registration returns a duplicate-ID error, the first registration remains authoritative, and the target invocation count is zero

#### Scenario: Invalid schema JSON
- **WHEN** a contract schema contains a duplicate nested key, non-finite number, or integer outside the IEEE-754 safe range
- **THEN** registration rejects the contract before dispatch and the target invocation count is zero

#### Scenario: MCP contract through callable registration
- **WHEN** a host attempts to register `source_type=MCP` with the current Python callable target path
- **THEN** registration rejects the mismatch and the target invocation count is zero

#### Scenario: Invalid Draft 2020-12 schema
- **WHEN** an input or output schema contains a malformed standard keyword value such as `"type": "not-a-type"`
- **THEN** registration returns a typed redacted error, no contract is inserted, and the target invocation count is zero

#### Scenario: Unsupported dialect
- **WHEN** a schema declares an older or unknown `$schema` dialect
- **THEN** registration rejects the contract before target retention

#### Scenario: Self-contained reference
- **WHEN** a valid schema refers to its own `$defs` using a local `$ref`
- **THEN** registration succeeds and the referenced rule is enforced at invocation

#### Scenario: External reference
- **WHEN** a schema refers to a network URL or file path outside the registered document
- **THEN** registration rejects it without fetching that resource or retaining the target

#### Scenario: Unknown keyword or backtracking pattern
- **WHEN** a schema contains a misspelled keyword or a `pattern` requiring backtracking
- **THEN** registration rejects the contract with a redacted error and the target invocation count is zero

#### Scenario: Callback registration requires a version
- **WHEN** a host registers a custom policy callback without a stable nonempty policy version
- **THEN** registration fails before retaining the target and no target invocation occurs

#### Scenario: Existing allowlist-only registration remains valid
- **WHEN** a host registers a valid callable contract with an allowlist and no policy callback
- **THEN** registration succeeds with the built-in policy version and its existing allowlist behavior

#### Scenario: Approver rules do not alter contract hashes
- **WHEN** trusted approver rules or the policy callback configuration change while contract fields remain identical
- **THEN** the three contract-hash values remain identical and any pending approval is governed by its separately bound policy version
