## Why

The public context and result surfaces do not yet expose every field named in [PRD §§5.2 and 14.1](../../../../docs/PRD.md), and the existing local timing script cannot establish the measurements or comparisons required by [§§15.3–15.4](../../../../docs/PRD.md). After the framework slice, the next P0 work is to reconcile that contract and produce reproducible release evidence while keeping the [project's safety boundary](../../../project.md) and the [owner's locked decisions](grill-qa.md) intact.

## What Changes

- Add a trusted, optional `correlation_id` to host invocation context across Python, PyO3, and Rust policy input. Preserve existing construction and keep the value out of model output, journal, audit, approval binding, and idempotency keys.
- Expose direct, additive host result fields for `outcome_certainty`, redacted `evidence`, normalized `error` (stable category plus reason code), and `audit_event_id` in the core, binding, and Python API. The core owns certainty and error classification. Unknown and uncertain reported failure retain their existing state, guard, and retry behavior. The Pydantic model-visible result does not gain these fields.
- Build a reproducible [PRD §15.3](../../../../docs/PRD.md) measurement path that separates local validation/drift/guard/policy and FFI crossing from durable commits, and reports JSON cost, effectful latency, concurrency throughput, and memory on documented hardware.
- Complete the [§15.4 comparison plan](../../../../docs/PRD.md) with matched fixtures and raw results for the test-only Python reference baseline, direct official MCP SDK, Pydantic AI with and without DispatchGuard, DispatchGuard itself, [Dataoad](https://github.com/getdatoad/datoad/blob/main/README.md), and [MCPHub](https://github.com/samanhappy/mcphub). Pin comparator revisions, identify unsupported capabilities and topology differences, and use deterministic fault scenarios for replay, drift, and authorization claims. Keep the reference execution baseline out of shipped wheels.
- Add a scoped threat model and security-boundary documentation; correct stale framework and wheel-status text; update public API, benchmark, limitations, readiness, and validation documentation from actual evidence. CI checks deterministic correctness; measured timing is reported from reference hardware rather than gated on shared-runner latency.

## Capabilities

### New Capabilities

- `public-invocation-contract`: Trusted context and direct, redacted host result fields, with core-owned certainty and error mapping.
- `release-benchmark-evidence`: Reproducible local measurements and equivalent-workload comparator matrix with pinned inputs, fault checks, raw results, and explicit limits.

### Modified Capabilities

- `native-python-boundary`: Carry the new context and result data through thin PyO3 conversion without duplicating core semantics or changing event-loop, GIL, or panic handling.
- `walking-skeleton-delivery`: Require readiness and security documentation to distinguish measured evidence, comparator limits, outstanding release controls, and unpassed adoption gates.

## Impact

**User-visible outcome and scope.** Hosts can read the [§14.1](../../../../docs/PRD.md) result fields directly and supply the [§5.2](../../../../docs/PRD.md) correlation ID. Readers can reproduce and inspect the full benchmark matrix and a scoped threat model. Primary requirements are FR-006, FR-007, FR-011, FR-015, and FR-022; FR-004, FR-008, FR-013, and FR-014 receive regression coverage where result classifications depend on their paths. This remains P0 completion and release-evidence work under [AGENTS.md §12](../../../../AGENTS.md), not a new adapter or execution feature.

**Layers and documentation.** The Rust core owns the new result classifications and trusted context field; PyO3 carries them with typed, redacted conversion; the Python API exposes them additively. Callable and MCP adapters, Pydantic model output, permit issuance, and policy authority keep their behavior. `reference/` gains only a test-only benchmark baseline. Benchmark tooling may use pinned test-only Dataoad and MCPHub installations after license and compatibility review; no production dependency is proposed. Review and update affected `README.md`, `openspec/project.md`, public API and architecture docs, adapter evidence and limitation docs, `docs/dependencies.md`, `docs/readiness-assessment.md`, and `docs/validation.md`. Review `AGENTS.md` for conflicts without changing its rules; keep the PRD frozen.

**Invariants and risks.** [AGENTS.md §2](../../../../AGENTS.md) items 1, 3, and 4 require explicit unknown certainty, uncertain reported failure, and continued guard blocking; items 2, 6, and 7 require unchanged journal-before-dispatch, final authorization, and permit gating; item 5 keeps MCP `isError` as `FAILED_REPORTED`. Items 8–11 require unchanged approval binding, redaction, deterministic hashes, and typed panic-safe FFI; item 12 constrains documentation. Tests must catch classification drift, raw-data leakage, and any adapter dispatch in denied or guard-blocked paths. Benchmark risks include mismatched topologies, unavailable comparator features, noisy timing, and accidental release claims; scripts and reports must expose these limits.

**ADR impact.** The owner approved [ADR-0020](../../../../docs/adr/0020-public-invocation-result-and-context-contract.md) for the material public API and FFI result/context contract, alongside accepted ADR-0002, ADR-0005, ADR-0006, and ADR-0019. Execution states and transitions, retry semantics, journal schema and durability, hashes and canonicalization, approval-token format, `DispatchPermit`, MCP protocol/error mapping, wheel targets, and Python/Rust version policy remain unchanged. No P1/P2 work, package publication, `LICENSE`, SBOM, trusted publishing, or package metadata is in this change. Those release controls and external Gate C/E evidence remain open; this proposal makes no production-readiness claim.
