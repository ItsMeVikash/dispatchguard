## 1. Core public contract (FR-006, FR-007, FR-011, FR-022)

- [x] 1.1 Add core result tests in `crates/dispatchguard-core/src/runtime.rs` for every certainty mapping in [public-invocation-contract](specs/public-invocation-contract/spec.md): success with withheld output, proven no-effect, uncertain `FAILED_REPORTED`, post-dispatch unknown/cancellation, and approval wait. Assert existing state, `unknown`, retry, and guard values do not change.
- [x] 1.2 Add core `OutcomeCertainty`, redacted `ResultErrorCategory`, and `ResultError` types in `crates/dispatchguard-core/src/state.rs` (or one tightly scoped core result module), with an exhaustive version-1 category vocabulary and safe `Other` fallback under [ADR-0020](../../../../docs/adr/0020-public-invocation-result-and-context-contract.md).
- [x] 1.3 Extend `crates/dispatchguard-core/src/runtime.rs` `ExecutionResult` construction with direct certainty, evidence, normalized error, and audit event ID. Map typed evidence and stable reason codes in the core; an observation error must never change an unknown outcome or uncertain reported failure into confirmed no-effect.
- [x] 1.4 Add optional trusted `correlation_id` to `crates/dispatchguard-core/src/policy.rs` `InvocationContext` and trusted policy input, with bounded redacted validation. Preserve principal/agent/tenant authority and current constructor behavior; do not add correlation to approval, idempotency, hashes, audit, or journal.
- [x] 1.5 Extend `tests/security/core_security.rs` to prove ambiguous effectful replay, `effect=UNKNOWN`, final authorization, durable `DISPATCHING`, and single-use permit checks remain unchanged after the result additions; assert zero target invocations for invalid, denied, awaiting, and guard-blocked cases.
- [x] 1.6 Extend the core approval tests to prove token replay, changed arguments, expiry, cross-tenant/principal use, and changed correlation ID grant no authority.
- [x] 1.7 Extend `crates/dispatchguard-core/src/idempotency.rs` and shared hash-vector tests to prove correlation ID does not affect key derivation or the three deterministic JCS hashes across key order and Python reference vectors.

## 2. PyO3, Python API, and failure-path evidence (FR-004, FR-006–008, FR-011, FR-013–015, FR-022)

- [x] 2.1 Update `crates/dispatchguard-py/src/lib.rs` native context entry points and result getters to carry optional correlation inward and core-owned certainty, evidence, redacted error, and audit ID outward. Keep conversion thin, typed error mapping, GIL release, off-loop disk scheduling, and pre/post-`DISPATCHING` panic behavior per [native-python-boundary](specs/native-python-boundary/spec.md).
- [x] 2.2 Update `python/dispatchguard/_native.pyi` signatures and result types to match the changed PyO3 surface, including optional correlation and the redacted error shape.
- [x] 2.3 Add optional trailing `correlation_id` to `python/dispatchguard/context.py` `HostContext`; preserve existing positional construction and keep it out of model and persisted data.
- [x] 2.4 Extend `python/dispatchguard/runtime.py` `InvocationResult` and native-to-Python conversion with direct fields and immutable `ResultError`; pass trusted correlation through `invoke` and `resume` without recomputing core certainty or error semantics.
- [x] 2.5 Update `python/dispatchguard/__init__.py` exports for the new public result/error types without renaming existing APIs.
- [x] 2.6 Extend `tests/ffi/test_policy_approval.py` for trusted correlation propagation, unchanged approval authority, and exact core-to-Python result values.
- [x] 2.7 Extend `tests/ffi/test_pydantic_result_boundary.py` for exact host result values without adding model-visible Pydantic fields.
- [x] 2.8 Extend `tests/conformance/test_callable_evidence_limits.py` for uncertain reported failure, lost response, deadlines, cancellation, withheld output, and exact certainty/error fields; assert zero target count on pre-dispatch cases.
- [x] 2.9 Extend `tests/conformance/test_mcp_adapter_transport.py` for redacted `PROVEN_LOCAL`/`SERVER_REJECTED`, `isError` as `FAILED_REPORTED`, uncertain effect, and lost-response certainty with target counters.
- [x] 2.10 Extend `tests/security/test_redaction.py` with canaries in correlation, arguments, headers, errors, and outputs; assert absence from returned error data, audit events, journal rows, and logs.
- [x] 2.11 Extend `tests/security/test_pydantic_ai_boundary.py` to prove new host fields and canaries do not enter model-visible tool results.
- [x] 2.12 Extend `tests/fault_injection/test_journal_lock.py` and the existing SQLite fault cases for locked/full/read-only journal; assert redacted no-effect results and zero target calls before dispatch.
- [x] 2.13 Extend `tests/fault_injection/test_callable_overload.py` for a full bounded queue, redacted pre-dispatch outcome, and zero target calls.
- [x] 2.14 Extend the process-kill recovery case for direct `UNKNOWN` certainty and a guard-blocked new call after `DISPATCHING`.
- [x] 2.15 Extend `tests/ffi/test_panic_injection.py` and the missing-record-lookup fault case for redacted pre-dispatch errors and post-dispatch unknown/guard fields; preserve the existing fault campaign.

## 3. Reproducible local measurement foundation (PRD §§15.3–15.4; FR-022)

- [x] 3.1 Verify current official source, exact versions or revisions, Python/protocol compatibility, and Apache-2.0-compatible licenses for test-only Dataoad and MCPHub; record pins and justification in a benchmark lock/manifest file before adding any dependency or image reference.
- [x] 3.2 Add a minimal execution baseline in `reference/` for the matched local callable and selected deterministic fault fixtures. Keep it test-only, explicitly non-shipped, and separate from production Python semantics.
- [x] 3.3 Add one deterministic effectful callable fixture in `tests/benchmarks/` with a target invocation counter, lost-response trigger, authorization inputs, and stable arguments shared across supported callable comparators.
- [x] 3.4 Add one loopback MCP fixture in `tests/benchmarks/` with a stable `tools/call` payload, reviewed contract, drift trigger, and pre/post-write fault controls shared across supported MCP comparators. Permit loopback only in tests.
- [x] 3.5 Add test-only core stage timing around validation, final drift decision, guard, and policy checks without moving or weakening the durable commit. Record the combined 1,000-tool check path excluding commit and stage costs, per [release-benchmark-evidence](specs/release-benchmark-evidence/spec.md).
- [x] 3.6 Add a feature-gated no-dispatch FFI crossing probe in the binding crate and, if needed, its existing feature configuration. Exclude the probe from release wheels and retain the two-crate workspace and no-new-unsafe rule.
- [x] 3.7 Add a `tests/benchmarks/` local-path runner that reports p50/p95 with 1,000 registered tools plus separate JSON serialization, FFI, effectful synchronous-commit, and event-loop heartbeat samples on documented hardware.
- [x] 3.8 Add benchmark measurements for bounded concurrency throughput, peak memory, and fingerprint throughput using the same fixture manifest; record warmup, sample counts, and storage/build settings.
- [x] 3.9 Add a benchmark report generator in `tests/benchmarks/` that derives summary metrics from machine-readable raw samples and refuses missing or non-equivalent results rather than inventing values.

## 4. Full matched comparator matrix and deterministic safety checks (PRD §15.4; FR-007, FR-015, FR-016)

- [x] 4.1 Add the direct official MCP SDK benchmark path using the loopback fixture and pinned supported SDK release; record transport topology and unsupported safety controls.
- [x] 4.2 Add the DispatchGuard official-SDK MCP benchmark path using the same payload and fixture; report core/FFI and transport costs separately where measured.
- [x] 4.3 Add the direct Pydantic AI `FunctionModel` benchmark path using the shared callable target and fixed model calls, without claiming framework-level safety controls it does not expose.
- [x] 4.4 Add the guarded Pydantic AI benchmark path using the same model and target; assert every parsed executable call reaches DispatchGuard and denied/awaiting/guard-blocked target counts stay zero.
- [x] 4.5 Add the pinned Dataoad comparator for the shared local effect fixture; record its observed UNKNOWN/reconciliation behavior and mark absent features as unsupported rather than equivalent.
- [x] 4.6 Add the pinned MCPHub comparator for the shared loopback MCP target; disclose its extra gateway hop, exact image/revision, protocol differences, and authentication settings.
- [x] 4.7 Add deterministic comparator safety tests in `tests/benchmarks/` for applied-effect/lost-response duplicate counts, contract drift, unauthorized dispatch, and unsupported cells. Run correctness checks in CI without a shared-runner latency gate.
- [x] 4.8 Add a clean-wheel contents check to the wheel workflow or existing packaging tests proving `reference/` execution baseline, external comparator packages, and timing probes are absent from release wheels.
- [x] 4.9 Run the pinned callable lane on documented reference hardware and save its manifest, fixture hashes, raw samples, and unsupported cells under `docs/benchmarks/`.
- [x] 4.10 Run the pinned framework lane on the same documented hardware and save its manifest, raw samples, and unsupported cells under `docs/benchmarks/`.
- [x] 4.11 Run the pinned MCP lane, including MCPHub, on the same documented hardware and save its manifest, raw samples, gateway topology, and unsupported cells under `docs/benchmarks/`; do not report an unrun comparator as measured.

## 5. Public documentation and threat model (PRD §§14.1, 15, 17; FR-006, FR-011, FR-015, FR-022)

- [x] 5.1 Create `docs/threat-model.md` covering trusted host identity, untrusted model/tool/provider data, result and audit redaction, journal and key boundaries, replay guard, benchmark fixtures, and residual risks without a certification claim.
- [x] 5.2 Create or update a public API/state/error reference in `docs/` defining certainty, evidence, category vocabulary, optional correlation, `audit_event_id` delivery limits, approval, unknown, and replay semantics from [public-invocation-contract](specs/public-invocation-contract/spec.md).
- [x] 5.3 Create `docs/benchmarks/README.md` with reproduction commands, matched lanes, raw-data schema, topology/capability limits, reference hardware, and the §15.3 ceiling calculation; link the actual raw results only after they exist.
- [x] 5.4 Update `README.md` installation and usage examples for the implemented public fields and benchmark/limitation links; retain the development-stage status and avoid unsupported execution claims.
- [x] 5.5 Update `docs/adapters/pydantic-ai.md` where host-visible result documentation changes; explicitly retain the narrower model-visible result and guard boundary.
- [x] 5.6 Update `docs/adapters/mcp.md` where host-visible evidence documentation changes; retain the verified transport table and `isError` mapping.
- [x] 5.7 Recheck the [C4 context](../../../../docs/architecture/c4-context-public-contract-evidence.md) and [container](../../../../docs/architecture/c4-containers-public-contract-evidence.md) diagrams against implemented ownership and comparator topology; correct only observed differences.
- [x] 5.8 Update `docs/dependencies.md` with tested benchmark-only pins and licenses and correct its stale statement that Pydantic wheel evidence is pending.
- [x] 5.9 Update `openspec/project.md` with actual public-contract and benchmark status, preserving the source hierarchy and remaining Gate C/E and packaging blockers.
- [x] 5.10 Update `docs/readiness-assessment.md` with current-binary evidence, the threat model, measured scope, unsupported comparator cells, and outstanding release criteria; remove its stale pre-framework conclusion.
- [x] 5.11 Update `docs/validation.md` with exact commands, raw benchmark and fault evidence, wheel results actually obtained, and limits; do not convert local timing or provider-free framework tests into a release or Gate C/E claim.
- [x] 5.12 Review `AGENTS.md` against the resulting behavior and docs; do not change its rules or the frozen `docs/PRD.md`. If either conflicts with the approved design, pause that decision for owner review before editing.

## 6. Verification and handoff

- [x] 6.1 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`; resolve only change-related findings without weakening existing tests.
- [x] 6.2 Run `cargo deny check && cargo audit` unconditionally, recording exact versions and license/advisory results; do not add unreviewed production dependencies.
- [x] 6.3 Run `maturin develop`, `pytest -q`, and `pytest tests/fault_injection tests/conformance -q`; run Ruff and `mypy --strict` for changed Python surfaces and preserve the existing security, FFI, and fault suites.
- [x] 6.4 Run the relevant existing canonicalization/strict-JSON property and fuzz regressions if their parsers or formats changed; add fuzz targets only if canonicalization or JSON parsing changes. Check canary redaction, zero-target denial, permit, approval, and kill-recovery evidence.
- [x] 6.5 Run `openspec validate public-contract-release-evidence --strict --no-interactive` and verify each delta spec scenario maps to code tests, benchmark checks, or explicit evidence without claiming unrun cases passed.
- [x] 6.6 Verify clean-installed wheels, the panic build, and the fault campaign on each claimed platform before updating current-binary support claims. If CI requires a user-authorized commit or push, record local evidence and leave platform claims pending until that run exists.
- [x] 6.7 Review the final diff for unchanged PRD, no unapproved `AGENTS.md` rule edit, no new unsafe or input-dependent core panic, no packaged test-only reference/probe, no raw-secret leak, and no production-readiness claim. Present the results for review without staging, committing, pushing, or publishing.
