# ADR-0009: Versioned ToolContract fingerprints

**Date**: 2026-12-18
**Status**: accepted
**Deciders**: Project owner

## Context

PRD FR-012 requires three SHA-256 hashes over RFC 8785 canonical JSON, each with a domain-separation prefix and algorithm version. Their byte format will become a compatibility contract for later drift pins and approval binding. The strict-input JCS implementation exists, but the field partition, optional-value normalization, and exact hash envelope need to be fixed before implementation. The owner resolved these choices in the `trusted-tool-contract-hashes` change's `grill-qa.md` and approved this ADR.

## Decision

For each kind, compute `SHA-256(ASCII("dispatchguard/tool-contract/<kind>") || 0x00 || JCS(field_object))`. The one-byte `0x00` terminates the domain prefix. `<kind>` is exactly `server-structural`, `server-semantic`, or `local`. Every field object has integer `"algorithm_version": 1`. Rust stores each digest as 32 bytes; external representations use lowercase 64-character hexadecimal text. Callers do not supply or override computed digests.

The structural object contains `name`, `input_schema`, `output_schema`, and explicit trusted `structural_extensions`. The semantic object contains `description`, `title`, and `annotations`. The local object contains `id`, `source_type`, `source_id`, `contract_version`, `effect`, `failure_semantics`, `idempotency`, `retry_policy`, `max_execution_time_ms`, `max_output_bytes`, `scope_key_fn_identifier`, and `owner`. The identity and version fields extend PRD section 10's local list by owner decision so target/version changes alter the local fingerprint. Arbitrary `metadata` and principal allowlists are excluded.

Normalize absent optional fields to JSON null, absent structural extensions to `{}`, and omitted effect and failure semantics to `UNKNOWN`. Idempotency defaults to mode and guarantee `NONE`; all v1 retry permissions default false. The default scope function has a fixed identifier, and custom functions require a stable developer-assigned identifier. Limits and provider windows are positive safe-range integers. Every JSON-bearing input is strictly parsed before hashing. A future format uses a new algorithm version and an explicit compatibility plan; v1 bytes do not change in place.

## Alternatives Considered

### Version only in the prefix

- **Pros**: The domain prefix alone identifies the format.
- **Cons**: The version is absent from the canonical object that cross-language vectors inspect.
- **Why not**: The owner chose a version field inside each JCS object while retaining kind-specific domain prefixes.

### Hash arbitrary metadata or the scope function body

- **Pros**: Fewer explicit declarations.
- **Cons**: Unrelated metadata could cause drift, and function code or runtime addresses are unstable across environments.
- **Why not**: Explicit structural extensions and a stable scope function identifier make changes intentional and reproducible.

## Consequences

### Positive

- Distinct domains prevent accidental cross-kind hash equivalence.
- Stable normalization and shared vectors make pins reproducible across Rust, Python reference code, and supported platforms.
- Trusted target and version changes are visible in the local fingerprint.

### Negative

- The v1 field set and encoding cannot be silently revised after pins are used.
- Hosts must classify structural extensions and name custom scope functions explicitly.

### Risks

- An omitted security-relevant extension can hide drift; registration and later adapters must explicitly classify supported server fields.
- A canonicalization or field-partition defect can invalidate pins; cross-language vectors, property tests, fuzzing, and an algorithm-version migration are required.
