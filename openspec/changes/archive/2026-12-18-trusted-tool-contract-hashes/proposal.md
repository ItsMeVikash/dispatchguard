## Why

The walking skeleton registers only a tool ID and a few safety fields; it cannot represent the trusted ToolContract required by [PRD §5.1 and FR-001](../../../docs/PRD.md), or compute the three contract hashes required by [PRD §10 and FR-012](../../../docs/PRD.md). The existing strict-input JCS core and shared vectors now provide the canonicalization foundation, so this change completes build step 2 before policy, approval, and adapter work depends on contract identity.

## What Changes

- Replace the minimal Rust registry entry with a validated, developer-owned ToolContract and separate trusted principal allowlist. Registration requires stable identity, provenance, owner, version, and strict-JSON input schema; it rejects duplicate IDs and malformed declarations before any target can be called.
- Compute three distinct, versioned SHA-256 hashes over JCS field objects in the Rust core: server structural, server semantic, and local contract. Structural extensions are explicitly declared; untrusted annotations cannot set effect. The local hash also covers trusted tool ID, source type and ID, and contract version, as approved in [grill-qa.md](grill-qa.md).
- **BREAKING:** Replace the skeleton Python `Runtime.register` arguments with a frozen `ToolContract` plus separate target, trusted principal allowlist, and optional scope callback. Return immutable `ContractHashes` produced by Rust. Update the thin PyO3 conversion, Python typing, examples, and affected tests.
- Add cross-language hash vectors and registration/security tests. Keep the Python reference test-only; production hashing remains in Rust.

The scope covers **FR-001 and FR-012**. Full JSON Schema 2020-12 validation and argument validation (FR-004), drift review and pinning, idempotency-key injection, new retry behavior, policy/approval expansion, and MCP dispatch follow their later build steps. Existing dispatch, journal, permit, and outcome semantics remain in force.

## Capabilities

### New Capabilities

- `trusted-tool-contracts`: Rust-owned ToolContract registration, trusted field validation, and the Python registration boundary.
- `contract-fingerprints`: Versioned structural, semantic, and local JCS hashes with deterministic cross-language evidence and read-only hash exposure.

### Modified Capabilities

None. The existing `canonical-json`, `durable-tool-dispatch`, and `native-python-boundary` requirements remain applicable; their implementation and tests will be extended to support the new capabilities.

## Impact

**User-visible outcome and layers.** Hosts can register an explicit contract and receive three reproducible fingerprints. The Rust core owns the model, validation, registry, and hashes; PyO3 converts data and returns typed errors; the Python API carries trusted contract data and callable/policy inputs; `reference/` and conformance tests verify bytes independently. The callable adapter continues to dispatch through its permit. MCP adapters and framework integrations are unchanged. See [technical context](../../project.md), [PRD §§5.1, 6, 10](../../../docs/PRD.md), and the owner’s locked [decisions](grill-qa.md).

**Invariants.** AGENTS.md invariants 3–4 stay protected by default `UNKNOWN` failure semantics and effect, and by keeping annotations untrusted. Invariants 6–7 stay protected by core registration validation, the existing immediate policy check, and the existing permit path. Invariant 9 requires redacted contract and hash errors; raw schemas, arguments, metadata, and secrets must not enter diagnostics or persistence. Invariant 10 is the direct goal: hash output must agree across field order, platforms, and the test-only Python reference. Invariant 11 requires typed pre-dispatch errors and panic containment at the new FFI entry point. Invariants 1–2, 5, 8, and 12 are preserved by leaving execution states, journal ordering, MCP result mapping, approval tokens, and outcome claims unchanged.

**ADR impact and risks.** A new ADR is required for the versioned hash envelope, exact field partition and normalization, digest encoding, and compatibility rules; it must be approved before application. The Python registration API change and FFI conversion/error behavior also need an explicit decision in the design and an ADR-impact assessment against ADR-0005 and ADR-0006. Accepted ADR-0004 governs the trusted scope callback and default scope. There is no planned change to state transitions, retry decisions, journal schema or durability, approval-token format, DispatchPermit, MCP protocol/error mapping, wheel matrix, or Python/Rust version policy. No new dependency is currently expected; any needed dependency must be justified and license-checked before application. The main risks are ambiguous hash inputs, incomplete server-extension classification, a contract mismatch across the FFI boundary, and accidental changes to the skeleton’s fail-closed dispatch path.
