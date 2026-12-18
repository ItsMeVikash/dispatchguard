## Context

The [proposal](proposal.md) covers FR-001 and FR-012 in [PRD §§5.1, 6, and 10](../../../docs/PRD.md). The walking skeleton's `ToolRegistration` contains only an ID, effect, failure semantics, and principal allowlist. The core already has strict JSON admission and JCS canonical bytes, but no ToolContract or contract fingerprints. [The owner’s locked decisions](grill-qa.md) define the new model and public registration shape. The approved [technical context](../../project.md) keeps all contract semantics in synchronous, unsafe-free Rust.

Relevant accepted decisions: [ADR-0003](../../../docs/adr/0003-dispatch-permit-consumption.md) keeps dispatch behind a single-use permit; [ADR-0004](../../../docs/adr/0004-minimal-policy-and-unresolved-action-guard.md) places scope callbacks in trusted Python and guard decisions in Rust; [ADR-0005](../../../docs/adr/0005-ffi-errors-panics-and-gil.md) governs the native error, panic, and GIL boundary; [ADR-0006](../../../docs/adr/0006-async-python-invocation-api.md) keeps invocation async and registration host controlled. ADR-0001/0002 govern journal and state behavior, which this change preserves. ADR-0007/0008 version and wheel policy remain in force.

### C4 context

```mermaid
C4Context
  title Contract registration context
  Person(host, "Host developer", "Defines trusted contracts and policy")
  System(guard, "DispatchGuard", "Registers contracts and gates tool calls")
  System_Ext(target, "Tool target", "Python callable now; MCP later")
  Rel(host, guard, "Registers contract and invokes tools")
  Rel(guard, target, "Dispatches after durable permit")
```

### C4 container view

```mermaid
C4Container
  title Host process and local persistence
  Person(host, "Host developer", "Supplies contract and identity")
  System_Boundary(application, "Host application") {
    Container(process, "Python host process", "Python, PyO3, Rust", "Contains DispatchGuard API, binding, and core")
    ContainerDb(journal, "Invocation journal", "SQLite", "Stores redacted dispatch and guard records")
  }
  Container_Ext(target, "Callable target", "Python", "Receives permitted calls")
  Rel(host, process, "Registers and invokes")
  Rel(process, journal, "Commits dispatch records", "SQLite")
  Rel(process, target, "Invokes with permit")
```

### C4 component view of the host process

```mermaid
C4Component
  title Contract registration components
  Component(api, "Python Runtime", "Python", "Carries frozen contract and trusted callback")
  Component(binding, "Native boundary", "PyO3", "Converts bytes, releases GIL, maps typed errors")
  Component(registry, "Contract registry", "Rust core", "Validates and stores contract and policy")
  Component(fingerprint, "Fingerprint engine", "Rust core", "Builds JCS objects and three SHA-256 digests")
  Component(canonical, "Strict JSON and JCS", "Rust core", "Admits input and emits canonical bytes")
  Rel(api, binding, "Sends serialized contract and allowlist")
  Rel(binding, registry, "Registers trusted data")
  Rel(registry, fingerprint, "Computes fingerprints before insertion")
  Rel(fingerprint, canonical, "Canonicalizes field objects")
```

## Goals / Non-Goals

**Goals:** Validate and register a trusted ToolContract in Rust; compute stable structural, semantic, and local hashes; return them through the updated Python registration API; preserve the existing authorization, guard, journal, permit, and recovery path; prove cross-language bytes and redacted failures.

**Non-Goals:** Full JSON Schema 2020-12 meta-schema or argument validation (FR-004), MCP dispatch, drift pin/review, provider idempotency-key injection, new retry decisions, policy/approval expansion, or journal schema changes.

## Decisions

### 1. One Rust-owned contract, with policy separate

Create typed `ToolContract` and `ContractHashes` in `dispatchguard-core`. Required nonempty fields are `id`, `name`, `source_type`, `source_id`, `contract_version`, and `owner`; `input_schema` must be present. `source_type` is `PYTHON_CALLABLE` or `MCP`, although the callable registration path accepts only `PYTHON_CALLABLE` until an MCP adapter exists. Optional schema, text, annotations, metadata, limits, scope identifier, effect, failure semantics, idempotency, and retry policy receive explicit defaults. A custom scope callback requires a stable developer-assigned identifier; the default has a fixed identifier. A registration holds its contract and hashes alongside the existing trusted principal allowlist, which is policy data and is not a contract-hash input. Duplicate IDs remain errors.

The Rust constructor validates required fields, typed enum values, positive limits and provider window, and strict JSON for schemas, annotations, extensions, and metadata. JSON Schema top-level booleans and objects are admitted; full dialect validation waits for FR-004. The core computes all hashes before inserting the registration, so invalid input leaves the registry unchanged. The core never trusts model arguments or MCP annotations to set `effect` or `failure_semantics`; both default to `UNKNOWN`. Typed idempotency mode/guarantee and conservative retry permissions are stored and hashed now, without changing current retry execution.

**Alternative considered:** Keep the minimal registration and calculate hashes in Python. That would duplicate security semantics outside the core and leave FR-001 incomplete. A temporary legacy conversion was considered and rejected by the owner in favor of the full public API update.

### 2. Three versioned JCS hash objects

The accepted [ADR-0009](../../../docs/adr/0009-versioned-tool-contract-fingerprints.md) fixes the exact v1 format below. The owner approved it, and the ADR file and index are updated.

`digest = SHA-256(ASCII("dispatchguard/tool-contract/<kind>") || 0x00 || JCS(field_object))`, where `0x00` is one NUL byte and `<kind>` is exactly `server-structural`, `server-semantic`, or `local`. Each `field_object` contains integer `"algorithm_version": 1`. Keep the digest as a fixed 32-byte Rust value; Python receives lowercase 64-character hex. A future format needs a new algorithm version and compatibility plan; v1 bytes never change in place.

| Kind | v1 field object after normalization |
| --- | --- |
| `server-structural` | `algorithm_version`, `name`, `input_schema`, `output_schema`, `structural_extensions` |
| `server-semantic` | `algorithm_version`, `description`, `title`, `annotations` |
| `local` | `algorithm_version`, `id`, `source_type`, `source_id`, `contract_version`, `effect`, `failure_semantics`, `idempotency`, `retry_policy`, `max_execution_time_ms`, `max_output_bytes`, `scope_key_fn_identifier`, `owner` |

`output_schema`, description, title, annotations, and limits become JSON `null` when absent; `structural_extensions` becomes `{}`. Effect and failure semantics become `UNKNOWN`; idempotency becomes `{ "mode": "NONE", "guarantee": "NONE" }`; retry permissions default false. Idempotency mode has a typed parameter for `HEADER`, `META`, or `ARGUMENT`; `PROVIDER_ENFORCED` has positive integer `window_ms`. The retry policy object has explicit booleans for proven pre-dispatch, atomic reported-failure, and read-only unknown retry permissions. All numeric hash fields must be positive where applicable and within the strict JSON safe-integer range. Optional omission and explicit normalized defaults yield identical digests. Arrays remain ordered; object properties use JCS UTF-16 ordering.

`structural_extensions` is a trusted explicit JSON object; every entry participates in the structural hash. Arbitrary `metadata` and the principal allowlist do not. The local hash includes identity and version fields in addition to PRD §10's listed local fields, as explicitly resolved by the owner in [grill-qa.md](grill-qa.md). `server_structural_hash` and the other computed hashes are outputs, never caller-provided inputs. No raw contract material or credentials enter audit events, journal rows, logs, or error text.

**Alternatives considered:** A version suffix in the prefix was rejected in the interview; the version resides in the JCS object while each kind retains a separate domain prefix. Hashing arbitrary metadata risks treating unrelated local values as server drift and could include secrets; explicit structural extensions avoid that. Hashing function code or a Python memory address is unstable, so the local hash uses a declared scope function identifier.

### 3. Python and FFI registration path

Expose frozen Python `ToolContract` and immutable `ContractHashes`. `Runtime.register(contract=..., target=..., allowed_principals=..., scope_key=...)` returns the hashes; `scope_key` may be absent for the PRD default. The default scope derives a constant marker plus `principal_id` from trusted host context so the existing `(tenant, tool, scope)` guard covers the whole tool per tenant and principal. A custom callback remains trusted Python code and must have the matching stable identifier in the contract. The contract object is a data carrier: Python serializes a defensive snapshot as strict JSON bytes, and Rust validates, normalizes, and hashes it. Python does not compute a production digest. The Python callable path rejects `source_type=MCP` before registration; it does not accept a target that can bypass the permit.

The PyO3 entry point transfers bytes and trusted principal IDs, then calls the synchronous core while the GIL is released. Registration performs no disk I/O; `Runtime.register` remains a host configuration call. Callers using an asyncio event loop schedule registration on a worker thread if contract size could stall the loop. Disk-touching invocation calls continue through the existing `asyncio.to_thread` path. Invalid contracts and duplicate IDs map to stable typed pre-dispatch Python errors with redacted text; no target invocation occurs. Catch panics at the new binding entry point under ADR-0005. Registration is before `DISPATCHING`, so a contained panic fails closed. Existing after-dispatch panic handling continues to return an explicit unknown outcome.

**Alternative considered:** Pass every contract field as a separate binding argument. One serialized data value keeps PyO3 thin, supports strict JSON admission, and makes the field partition reviewable in the core. A separate hash lookup API was considered; returning immutable hashes from registration makes FR-012 observable at the point the contract is accepted.

### 4. Conformance and security evidence

Add shared contract-hash vectors under `tests/conformance/vectors/`, checked independently by Rust and the test-only Python `reference/` implementation. Cover key-order and whitespace invariance, Unicode ordering, optional-field normalization, changed fields in each hash category, source/version changes, malformed strict JSON, unsafe integers, and domain separation. Add Rust property tests and a coverage-guided fuzz target for contract JSON admission/hash construction, plus Python/FFI tests for registration, typed/redacted errors, hash exposure, event-loop behavior, and zero target calls on rejected registration. Preserve existing journal, permit, guard, and panic tests.

**Alternative considered:** Test only fixed hash examples. Property, fuzz, and cross-language checks are needed because a single canonicalization or normalization defect could change future pins on a different platform.

## Risks / Trade-offs

- **Hash format becomes a compatibility contract** → use accepted ADR-0009 and pin exact v1 bytes with shared vectors before implementation.
- **An omitted extension might hide server drift** → require explicit trusted classification at registration; the future MCP adapter must classify supported server fields before using these fingerprints.
- **Python's frozen data class does not deep-freeze nested mappings** → serialize a defensive snapshot before the GIL-released native call and never retain caller-owned mutable JSON values as authoritative core state.
- **Synchronous registration can consume CPU on the event loop** → document host configuration timing and use a worker thread when registration occurs during asyncio operation; native hashing releases the GIL.
- **A registration failure might leave a callable in Python's map** → insert the Python target only after Rust confirms registration and returns hashes.
- **Default scope could accidentally combine principals** → derive its scope key from trusted `principal_id` and test isolation and replay blocking.

## Migration Plan

1. Add Rust contract and hash types, strict admission, and registry integration while preserving the existing dispatch ordering and policy path.
2. Replace the Python/PyO3 registration arguments and update examples, type stubs, and FFI/security tests in the same change. The skeleton API is pre-release; callers must provide a complete `ToolContract` after this change.
3. Run local required commands, shared vectors, property/fuzz checks, and the existing wheel CI matrix before claiming completion. Roll back code and vectors together if a v1 hash defect is found before pins are used; after pins are used, introduce a new algorithm version instead of silently changing v1 output.

## Open Questions

No product-design question remains from [grill-qa.md](grill-qa.md). ADR-0009 is approved. The scoped proposal still requires explicit owner approval before implementation under AGENTS.md.
