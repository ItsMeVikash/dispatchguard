# Grill decisions — public contract and release evidence

The owner answers below govern this change's proposal, design, specs, and tasks. The PRD remains frozen.

## Locked decisions

### 1. Direct public result fields

**Question:** Should `ExecutionResult` expose the fields named in PRD §14.1 as direct, additive public fields?

**Recommendation:** Add core-owned `outcome_certainty` and evidence classification, a stable redacted error, and `audit_event_id` across Rust, PyO3, and Python, while retaining existing fields for compatibility.

**Owner answer:** Add the direct fields (recommended).

**Planning consequence:** Specify additive public fields across the core result, PyO3 binding, and Python `InvocationResult`. Preserve current state, retry, unknown, and audit semantics; do not infer certainty in Python or revise the PRD.

### 2. Trusted correlation ID

**Question:** How should the missing PRD §5.2 `correlation_id` enter the public context?

**Recommendation:** Add an optional host-supplied field to `HostContext` and core `InvocationContext`, pass it through PyO3 to trusted policy callbacks, preserve existing three-argument construction, and do not persist or show it to the model.

**Owner answer:** Add optional trusted field; do not persist (recommended).

**Planning consequence:** Treat `correlation_id` as trusted, optional context only. It grants no authority, is not bound into approvals or idempotency keys, and must not appear in audit, journal, or model-visible results.

### 3. Outcome certainty mapping

**Question:** How should the core populate the new `outcome_certainty` field?

**Recommendation:** `SUCCEEDED` maps to `CONFIRMED_SUCCESS` even if output is withheld; `FAILED_REPORTED` maps to `REPORTED_FAILURE` even when effect is uncertain; post-dispatch unknown or cancellation maps to `UNKNOWN`; proven non-dispatch maps to `CONFIRMED_NO_EFFECT`; nonterminal states such as `AWAITING_APPROVAL` use `None`. Retain state and `effect_uncertain` beside it.

**Owner answer:** Use this core-owned mapping (recommended).

**Planning consequence:** The core owns the mapping. `REPORTED_FAILURE` must not imply no effect, and an uncertain effect keeps the unresolved-action guard and `do_not_retry` behavior.

### 4. Public evidence

**Question:** What should the new public `evidence` field contain?

**Recommendation:** Expose the core's existing redacted evidence code, including `PROVEN_LOCAL` or `SERVER_REJECTED` when applicable, and `None` where no specific evidence exists; never return raw transport exceptions or provider payloads.

**Owner answer:** Expose core redacted evidence code (recommended).

**Planning consequence:** Carry the core evidence code directly through PyO3 into `InvocationResult`. Audit and result evidence must agree where an evidence code is present; Python must not classify transport events.

### 5. Normalized result error

**Question:** What shape should PRD §14.1's normalized result `error` have?

**Recommendation:** An immutable, redacted `ResultError` with a stable category and existing reason code, or `None` when there is no error. The core chooses both; PyO3 and Python expose them. Raw exceptions and provider payloads stay out, while typed API exceptions remain.

**Owner answer:** Use redacted category plus reason code (recommended).

**Planning consequence:** Specify and document the category vocabulary and state-to-category mapping in the design and specs, with failure-path and canary tests. Preserve the current `reason_code` and Python exception hierarchy.

### 6. Benchmark scope

**Question:** How much benchmarking should this change include?

**Recommendation:** Complete PRD §15.3 local-path measurements and a reproducible Python-reference baseline now, leaving §15.4 external topology comparisons for later release work.

**Owner answer:** Full §15.4 comparison matrix now.

**Planning consequence:** The proposal must cover equivalent-topology comparisons for the Python reference, direct official MCP SDK, Pydantic AI with and without DispatchGuard, one gateway, one existing idempotency or contract library from PRD §1.3, and DispatchGuard. It must include scripts, raw results, hardware/build metadata, local overhead, concurrency throughput and memory, fingerprint throughput, duplicate dispatch under injected faults, drift detection, and unauthorized-dispatch prevention. Missing comparator access or non-equivalent topology must be reported as a limitation, never filled with invented results.

### 7. Existing-library comparator

**Question:** Which PRD §1.3 library should anchor the required comparison?

**Recommendation:** Dataoad, because its published source describes explicit UNKNOWN status and a durable local receipt, making its failure model closer to this runtime than argument-key deduplication alone.

**Owner answer:** Use Dataoad (recommended).

**Planning consequence:** Pin an exact Dataoad version or revision, use a common fake provider and fault scenarios where supported, state non-equivalent feature boundaries, and cite the source: https://github.com/getdatoad/datoad/blob/main/README.md. Do not assert production readiness or novelty for either project.

### 8. Gateway comparator

**Question:** Which gateway should be the PRD §15.4 comparator?

**Recommendation:** MCPHub, whose documented per-server Streamable HTTP endpoint can proxy the local MCP fixture used by direct SDK and DispatchGuard paths.

**Owner answer:** Use MCPHub (recommended).

**Planning consequence:** Pin an exact revision or image digest, use loopback only for the benchmark, disclose the additional gateway hop and protocol differences, and cite the source: https://github.com/samanhappy/mcphub. A missing executable or incompatible protocol must be reported transparently.

### 9. Packaging boundary

**Question:** Should this change also add release packaging controls (`LICENSE`, SBOM generation, trusted publishing, and package metadata)?

**Recommendation:** Leave those controls for a follow-up because this change already covers cross-boundary public API work and the full PRD §15.4 benchmark matrix.

**Owner answer:** Keep packaging controls in a follow-up (recommended).

**Planning consequence:** Record the missing release controls in readiness and validation documentation. This change does not publish packages or claim release readiness; license selection, SBOM, trusted publishing, and metadata remain separate work.

### 10. ADR for the public contract

**Question:** Should the cross-boundary result and context contract be recorded in a new ADR?

**Recommendation:** Create ADR-0020 to lock the direct result fields, core-owned certainty and redacted error mapping, optional trusted correlation ID, and compatibility with ADR-0005, ADR-0006, and ADR-0019.

**Owner answer:** Create ADR-0020 for the public contract (recommended).

**Planning consequence:** Draft ADR-0020 and update the ADR index during artifact drafting, then obtain owner approval of the ADR before treating the change as apply-ready. Benchmark methodology belongs in the design and validation records.

**Follow-up owner approval:** The owner said “adr approved” when directing continuation. ADR-0020 is recorded as accepted in `docs/adr/` with its index entry.

### 11. Framework visibility of new fields

**Question:** Should the new `evidence`, `outcome_certainty`, and `ResultError` fields also appear in Pydantic AI model-visible tool results?

**Recommendation:** Keep them host-visible only; preserve the existing fixed, redacted model result fields and unresolved-action guard behavior.

**Owner answer:** Keep new fields host-visible only (recommended).

**Planning consequence:** Document and test the host result additions without expanding `_model_result` or exposing correlation IDs, transport detail, error categories, or audit IDs to the model.

### 12. Error presence and certainty

**Question:** When should `ResultError` be populated?

**Recommendation:** Populate it only for a classified execution or validation error; policy denial, approval wait, and guard block use state and reason code without a result error. A timeout or transport error can coexist with `UNKNOWN` certainty because the error describes observation, not effect.

**Owner answer:** Use classified errors without changing certainty (recommended).

**Planning consequence:** The core must specify a stable category vocabulary and mapping, including uncertain post-dispatch observations. Tests must prove an error category cannot convert unknown into failure or relax the unresolved-action guard.

### 13. Benchmark enforcement

**Question:** How should benchmark results be enforced?

**Recommendation:** Run deterministic correctness and fault scenarios in CI, and use a repeatable benchmark command with raw samples and environment metadata for measured performance on reference hardware. Do not turn variable shared-runner latency into a blocking test.

**Owner answer:** CI correctness; measured performance record (recommended).

**Planning consequence:** Validate safety outcomes in CI. Publish scripts, pinned comparator versions, raw measurements, and the PRD p95 calculation with hardware/build context; state timing limits and do not infer release readiness from a local benchmark.

### 14. Threat model documentation

**Question:** Should this change include the PRD §17 threat model and security boundary documentation?

**Recommendation:** Yes, review the new host-visible fields and benchmark fault paths against redaction, trusted identity, replay safety, and fixture boundaries, without claiming certification.

**Owner answer:** Include threat model and boundary docs (recommended).

**Planning consequence:** Include a scoped threat model and limitations update in the proposal and tasks. Supply-chain release controls stay in the packaging follow-up.

### 15. Error category stability

**Question:** Should `ResultError.category` be a closed, documented core-owned vocabulary?

**Recommendation:** Use a versioned set for invalid input, local execution, timeout, transport loss, remote-reported error, output handling, and internal failure, with a safe `Other` fallback; keep reason codes for detail and exclude raw messages.

**Owner answer:** Closed vocabulary with safe fallback (recommended).

**Planning consequence:** The design must enumerate exact category names and map core reason/evidence codes exhaustively. Any new category needs public API review; unknown inputs use the redacted fallback without altering outcome certainty.

### 16. Python-reference execution baseline

**Question:** The current `reference/` package has helper algorithms but no complete invocation path. Should this change add a test-only execution path for the required comparator?

**Recommendation:** Add a minimal, explicitly non-shipped reference path for the common local fixture and selected fault cases, labeling supported capabilities and keeping production semantics in Rust.

**Owner answer:** Add test-only reference execution baseline (recommended).

**Planning consequence:** Benchmark the reference on matched workloads, keep it out of wheels and the public runtime, and report capability gaps instead of presenting it as a drop-in implementation.
