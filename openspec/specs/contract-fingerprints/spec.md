# contract-fingerprints

## Purpose

Define deterministic, versioned hashes for trusted tool contract fields.

## Requirements

### Requirement: Contract fingerprints use three versioned JCS domains

The Rust core SHALL compute SHA-256 over RFC 8785 canonical JSON for each of `server_structural_hash`, `server_semantic_hash`, and `local_contract_hash`, using the exact domain prefix, NUL separator, version field, field sets, normalization, and digest encoding in accepted ADR-0009. The structural object SHALL cover name, input and output schemas, and explicit structural extensions. The semantic object SHALL cover description, title, and annotations. The local object SHALL cover effect, failure semantics, idempotency, retry policy, limits, scope function identifier, owner, tool ID, source type and ID, and contract version. Callers SHALL NOT supply a computed digest as trusted input.

#### Scenario: Equivalent JSON field order
- **WHEN** two valid contracts differ only in object-property order or insignificant whitespace inside JSON fields
- **THEN** all three hashes have byte-identical digests

#### Scenario: Distinct hash domains
- **WHEN** the same canonical field object is hashed under the structural, semantic, and local domains
- **THEN** the three digest values differ

#### Scenario: Changed input schema
- **WHEN** a valid contract changes only its input schema
- **THEN** its structural hash changes while its semantic and local hashes remain unchanged

#### Scenario: Changed description
- **WHEN** a valid contract changes only its description or annotations
- **THEN** its semantic hash changes while its structural and local hashes remain unchanged

#### Scenario: Changed trusted source
- **WHEN** a valid contract changes only its source ID or contract version
- **THEN** its local hash changes while its structural and semantic hashes remain unchanged

#### Scenario: Untrusted annotation does not change effect
- **WHEN** an annotation changes from read-only to non-read-only while trusted effect is unchanged
- **THEN** the semantic hash changes and the local hash and registered effect remain unchanged

### Requirement: Hash input normalization is stable and strict

The core SHALL normalize omitted optional values to the explicit ADR-0009 defaults before hashing. It SHALL treat omitted values and their explicit normalized equivalents identically. It SHALL reject duplicate JSON keys, non-finite values, and unsafe numeric integers in hash input before emitting any digest. It SHALL hash the identifier of a custom scope function, never its function body or memory address. Arbitrary metadata and trusted principal allowlists SHALL NOT enter any of the three hash objects.

#### Scenario: Optional field omitted or explicit default
- **WHEN** one valid contract omits optional fields and another supplies the equivalent explicit null, empty-extension object, and conservative defaults
- **THEN** each corresponding digest is identical

#### Scenario: Structural extension changes
- **WHEN** one trusted structural extension declaration changes and all other fields stay the same
- **THEN** only the structural hash changes

#### Scenario: Metadata or allowlist changes
- **WHEN** only arbitrary metadata or the trusted principal allowlist changes
- **THEN** the three contract hashes remain unchanged

#### Scenario: Scope callback implementation changes without identifier change
- **WHEN** the Python callback object changes but its stable registered identifier and all contract fields remain the same
- **THEN** the local hash remains unchanged

#### Scenario: Invalid hash input
- **WHEN** a schema or extension contains duplicate nested keys or an unsafe numeric integer
- **THEN** registration emits no hash, reports a typed redacted error, and the target invocation count is zero

### Requirement: Fingerprints are reproducible across languages and platforms

The Rust core and test-only Python reference SHALL produce byte-identical digests for shared contract vectors under `tests/conformance/vectors/`, including Unicode key ordering, optional-field defaults, category isolation, and rejected input. The Python reference SHALL NOT be shipped or used as a production fallback. Python registration SHALL expose the Rust digests as immutable lowercase 64-character hex strings.

#### Scenario: Shared accepted vector
- **WHEN** Rust and the Python reference process the same accepted contract vector on a supported platform
- **THEN** both produce the vector's exact three expected digests

#### Scenario: Shared rejected vector
- **WHEN** Rust and the Python reference process a vector with malformed or unsafe JSON
- **THEN** both reject it without a digest or raw-input diagnostic

#### Scenario: Python caller reads registered hashes
- **WHEN** a valid Python callable contract is registered
- **THEN** `Runtime.register` returns immutable `ContractHashes` containing three lowercase 64-character hex digests produced by Rust
