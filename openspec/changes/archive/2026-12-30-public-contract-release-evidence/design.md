## Context

The [proposal](proposal.md) closes the [PRD §§5.2, 14.1, 15.3–15.4, and 17](../../../../docs/PRD.md) gaps identified after the Pydantic adapter slice. `HostContext` and core `InvocationContext` lack `correlation_id`; core `ExecutionResult` and Python `InvocationResult` expose state, retry, uncertainty, and redacted audit metadata but not the named direct certainty, evidence, normalized error, or audit ID fields. The existing Gate D script times a completed invocation with journal commits, so it does not isolate the PRD local-path ceiling. The [locked answers](grill-qa.md) and accepted [ADR-0020](../../../../docs/adr/0020-public-invocation-result-and-context-contract.md) govern this design.

The host owns identity and approval authentication. Python owns async scheduling and adapters; PyO3 is thin; the synchronous Rust core owns authorization, certainty, error classification, permits, guard, and journal. Existing [C4 context](../../../../docs/architecture/c4-context-public-contract-evidence.md) and [container](../../../../docs/architecture/c4-containers-public-contract-evidence.md) views show the host/result and test-only benchmark boundaries. ADR-0002, ADR-0003, ADR-0004, ADR-0005, ADR-0006, ADR-0015, ADR-0018, and ADR-0019 remain controlling for states, permits, replay, FFI, MCP, audit, and framework output.

## Goals / Non-Goals

**Goals:**

- Provide additive, directly readable PRD result fields without deriving execution semantics in Python or changing model-visible tool output.
- Carry optional trusted correlation context to policy evaluation without making it authority or persistent data.
- Measure the PRD local path and full comparison matrix with reproducible scripts, pinned comparators, raw data, and explicit topology and capability limits.
- Document the threat model, public result meanings, measured evidence, and outstanding release blockers.

**Non-Goals:**

- Change execution states, retries, approval tokens, dispatch permits, journal schema, MCP error mapping, or the Pydantic tool-result mapping.
- Ship the Python reference as a fallback, add a gateway to the product, publish a package, or claim Gates C/E or production readiness.
- Add `LICENSE`, SBOM, trusted publishing, or package metadata; those have a separate follow-up.

## Decisions

### 1. Core-owned, additive host contract

Add optional `correlation_id` at the end of Python `HostContext` and core `InvocationContext`, and thread it through native entry points and the trusted Python policy callback. Preserve existing positional construction and trusted principal/agent/tenant handling. Bound and validate the value as host context with redacted errors. Do not copy it into journal rows, audit events, approval tokens, idempotency derivation, or Pydantic model output. Existing preflight snapshots still use trusted context; a changed correlation value grants no authority and cannot change a token binding.

Add core `OutcomeCertainty` and `ResultErrorCategory` types and a redacted `ResultError { category, code }`, exposed by thin PyO3 getters and an immutable Python result value. `InvocationResult` retains existing fields and gains direct `outcome_certainty`, `evidence`, `error`, and `audit_event_id`; the native result does the same. The audit ID identifies the constructed event and does not itself prove durable downstream delivery. `evidence` uses the core's existing redacted evidence code or `None`, and must agree with final audit evidence when present. Raw provider exceptions, arguments, and results never become result error data. Python `_result` converts types without reclassifying states or retry decisions.

| Core outcome | Public certainty | Required distinction |
| --- | --- | --- |
| `SUCCEEDED`, including withheld output | `CONFIRMED_SUCCESS` | Withholding does not undo execution. |
| Proven pre-dispatch rejection, denial, invalidity, expiry, or cancellation | `CONFIRMED_NO_EFFECT` | No target invocation; evidence is present only if the core has a specific code. |
| `FAILED_REPORTED` | `REPORTED_FAILURE` | `effect_uncertain` can still be true; effectful guard and `do_not_retry` remain. |
| `UNKNOWN_AFTER_DISPATCH` or `CANCELLED_AFTER_DISPATCH` | `UNKNOWN` | Preserve `unknown=true` and core replay decision. |
| Nonterminal `AWAITING_APPROVAL` or `DISPATCHING` | `None` | No completed outcome is asserted. |

The closed version-1 category vocabulary is `InvalidInput`, `LocalExecutionError`, `Timeout`, `TransportLost`, `RemoteToolError`, `OutputUnavailable`, `InternalError`, and `Other`. Classify from core state plus typed evidence or existing stable reason code using an exhaustive mapping; a new code uses the safe `Other` fallback pending API review. `ResultError` is `None` for success, approval wait, policy denial, guard block, and other states without a classified execution or validation error. A timeout or transport category may accompany `UNKNOWN` certainty; it describes the observation, not whether an effect occurred. The existing Python exception hierarchy remains for API errors that are raised instead of returned.

**Alternatives:** Indirect audit lookups leave §14.1 unmet; Python-side category inference duplicates core semantics; exposing categories to the model expands its information surface without enforcing safety. ADR-0020 rejects those paths.

### 2. Preserve the FFI and dispatch boundary

The binding carries optional correlation context inward and redacted result fields outward. Existing native calls that may touch SQLite continue to run off the event loop and release the GIL; large validation retains GIL release. Conversion itself performs no journal I/O or state mapping. Existing typed errors and panic containment remain: a pre-`DISPATCHING` fault fails closed; a possible post-dispatch effect stays unknown and guarded. No adapter receives a new dispatch authority, and no result field changes `DispatchPermit` consumption.

Rust, FFI, Python, security, and conformance cases must cover success with withheld output, invalid and denied zero-target paths, `PROVEN_LOCAL` and `SERVER_REJECTED`, MCP `isError`, uncertain callable and MCP reported failure, lost-response unknown, cancellation on both sides of dispatch, journal failure, and missing unresolved-record lookup. Canary inputs must remain absent from returned errors, audit, journal, logs, and Pydantic output. Approval, guard, and replay regression tests retain zero target counts where dispatch is prohibited.

**Alternative:** A Python wrapper around `reason_code` is smaller but can misclassify an unknown effect and violates the core-ownership rule.

### 3. Benchmark matched paths and disclose topology

Use deterministic local fixtures with one effectful fake provider and one loopback MCP server. Define separate lanes, so latency comparisons never silently compare different execution paths:

| Lane | Paths | Comparable workload |
| --- | --- | --- |
| Local callable | DispatchGuard, test-only Python reference, Dataoad | Same Python target, arguments, side-effect counter, and injected faults; capability differences marked `not supported`. |
| Framework | Pydantic AI direct and guarded with DispatchGuard | Same `FunctionModel` tool calls and target; report framework and guard overhead separately. |
| MCP | Direct official SDK, DispatchGuard through official SDK, MCPHub proxy | Same loopback MCP target and `tools/call` payload; disclose MCPHub's extra network hop and protocol/version differences. |

Pin Dataoad and MCPHub to exact tested revisions or image digest and record licenses and test-only setup. Keep the reference path out of wheels and restrict it to benchmark/conformance fixtures; production execution semantics remain Rust-owned. Each lane records supported capabilities and `not supported` rather than fabricating values for unavailable drift, authorization, or replay controls. The direct SDK and framework paths are comparison baselines, not equivalent safety claims.

For §15.3, use a read-only allowed preflight and final drift-check measurement path with 1,000 registered tools; instrument the core stage boundary in test builds so the validation, drift, guard, and policy total excludes the durable commit. Report the combined p50/p95 and stage samples, then separately report JSON serialization, a test-only FFI crossing probe, effectful synchronous-commit latency, concurrency throughput, peak memory, fingerprint throughput, and event-loop responsiveness. Test-only probes grant no dispatch capability and are absent from release wheels. Explain any checks performed at registration or cache refresh rather than mislabeling them as per-call work.

The benchmark command emits machine-readable raw samples and a manifest containing exact dependency and comparator revisions, wheel/build mode, OS/CPU, Python/Rust versions, storage mode, workload schema, warmup, sample count, concurrency, and fixture hashes. A report derives p50/p95 from those samples and records every unsupported or non-equivalent cell. CI runs deterministic fault and counter assertions for duplicate dispatch, drift, and unauthorized-call prevention; reference-hardware timing is observational and is not a shared-runner CI gate. The PRD <2 ms ceiling is reported with its exact measured scope, never advertised as universal throughput.

**Alternatives:** The current completed-call script includes journal commits and cannot isolate the ceiling. A single ranking across callable, framework, and gateway paths would conceal topology costs. Shared-runner latency gates would be noisy and flaky.

### 4. Evidence and documentation remain scoped

Create a threat model covering trusted host identity, untrusted model arguments and tool metadata, provider responses, redacted result and audit fields, local journal and key boundary, benchmark fixtures, and residual races. Update README/API examples, ADR/C4 links, adapter limitations, `openspec/project.md`, dependency and benchmark records, `docs/readiness-assessment.md`, and `docs/validation.md` from observed results. Correct the stale claims that framework wheel evidence is pending or absent. Do not change `AGENTS.md` rules or the frozen PRD; raise a conflict before doing either. State the missing license, SBOM, trusted publishing, provider-specific integration, and Gates C/E explicitly.

**Alternative:** Updating only the benchmark report would leave misleading public status text and no security boundary review.

## Risks / Trade-offs

- **Misleading certainty or error category** → Keep exhaustive core mapping, `effect_uncertain` alongside `REPORTED_FAILURE`, and unknown/guard regression tests across all three layers.
- **Correlation or error data leak** → Bound context input, use fixed redacted categories/codes, inspect model output and storage with canary tests, and keep correlation out of persistent records.
- **Audit ID misunderstood as delivery proof** → Document that delivery requires audit health/drain acknowledgment evidence.
- **Benchmark mismatch or comparator incompatibility** → Pin revisions, publish manifests and raw samples, separate lanes, mark unsupported cells, and disclose the gateway hop and any protocol difference.
- **Timing noise or accidental release claim** → Measure on documented reference hardware, keep CI timing nonblocking, report variance and method, and retain the development-stage readiness status.
- **Test-only hooks or reference code shipped by accident** → Feature-gate probes, inspect clean wheels, and test package contents.

## Migration Plan

The API addition is additive: old `HostContext` construction, existing result fields, journal files, and approval tokens stay valid. Update Rust and PyO3 types together, then Python stubs/result conversion, then tests and docs. Validate clean-installed wheels on the existing claimed matrix before citing current-binary evidence. A rollback uses the prior wheel without journal migration; callers using new fields must require the new package version. Benchmark data and third-party fixtures do not ship in wheels. No package is published by this change.

## Open Questions

No owner-level product decision remains. Implementation must verify exact Dataoad and MCPHub revisions, licenses, fixture compatibility, and the location of final drift-check timing before recording benchmark results. Any conflict with the frozen PRD, `AGENTS.md`, or accepted ADRs pauses the affected work for owner review.
