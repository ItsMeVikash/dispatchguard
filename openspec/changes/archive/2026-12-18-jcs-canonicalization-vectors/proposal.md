## Why

The walking skeleton has strict JSON parsing, but no RFC 8785 canonicalizer or shared Rust/Python vectors. Establishing canonical bytes now gives the next contract-hashing change a tested, deterministic input format while Gates A and B continue. This is the first, limited slice of [FR-012](../../../../docs/PRD.md) and [AGENTS.md build step 2](../../../../AGENTS.md).

## What Changes

- Add a Rust core API that accepts strict JSON and returns RFC 8785 canonical UTF-8 bytes, with typed errors for invalid or unsupported input. Keep canonicalization semantics in the core.
- Add a pure-Python reference implementation used only for tests and shared conformance vectors under `tests/conformance/vectors/`. Cover RFC examples and adversarial cases for key ordering, number serialization, Unicode, duplicate keys, and unsafe integers.
- Add deterministic Rust/Python vector checks, property tests, a canonicalization fuzz target, and security regression tests. Verify the selected crate's Rust 1.100 compatibility, license, and vector results before adopting it.
- Document the canonicalization boundary and its limitations. The current journal `arguments_hmac` and dispatch path remain as they are.

The user-visible outcome is a tested foundation for stable contract fingerprints; this change does not expose new Python runtime behavior. It does not yet add ToolContract, the three production hashes, domain-separation prefixes, approval bindings, drift policy, or adapter changes. FR-012 is **not complete** until those later pieces are implemented.

## Capabilities

### New Capabilities

- `canonical-json`: Strict JSON acceptance and RFC 8785 canonical byte output in the Rust core, verified against shared Rust/Python vectors.

### Modified Capabilities

None. The existing walking-skeleton capabilities do not change their requirements.

## Impact

- **Requirements and context:** [PRD §6 FR-012, §10, §12.4, §14.3, §15.2](../../../../docs/PRD.md), [technical context](../../../../openspec/project.md), and [AGENTS.md §§2, 5, 8–9, 12](../../../../AGENTS.md).
- **Layers:** Rust core, test-only `reference/`, shared conformance and security tests, and dependency policy documentation. No change to the PyO3 binding, Python public API, adapters, integrations, journal schema, or wheel matrix.
- **Dependency:** Prefer a small existing RFC 8785 Rust crate behind the core API. Adoption requires license compatibility, Rust 1.100 build, and vector conformance; retain the existing strict JSON admission rules. The Python reference is test-only and is not packaged.
- **Invariants:** Directly advances invariant 10 (deterministic JCS bytes). Tests must prove cross-language byte identity and rejection of malformed/ambiguous input. Invariants 1–9, 11, and 12 remain protected by the unchanged state, journal, permit, approval, FFI, and adapter paths; security tests must check that canonicalization errors never expose raw arguments or secrets.
- **Primary risks:** ECMAScript number formatting (including negative zero), UTF-16 property ordering, Unicode handling, duplicate-key rejection, and safe-integer enforcement can produce silent hash divergence if implemented inconsistently.
- **ADR impact: none.** The [PRD §10](../../../../docs/PRD.md) already fixes RFC 8785 as the format; [ADR-0007](../../../../docs/adr/0007-python-and-rust-version-policy.md) fixes the version and dependency policy. This proposal does not decide a new hashing format, execution state, retry rule, journal durability or schema, approval token format, FFI mapping, permit rule, MCP mapping, wheel platform, version floor, or public API. Any candidate dependency that fails the existing policy needs a separate decision before adoption.
