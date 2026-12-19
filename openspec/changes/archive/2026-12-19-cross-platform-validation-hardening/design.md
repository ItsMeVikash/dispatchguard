## Context

The accepted [proposal](proposal.md) and owner answers in [grill-qa.md](grill-qa.md) limit this change to cross-platform evidence and honest readiness reporting. The current [wheel workflow](../../../../.github/workflows/wheels.yml) builds Linux x86_64, macOS arm64, and Windows x86_64 wheels but runs only selected Rust vector tests and selected Python FFI/conformance tests. [Run 50316059393](https://github.com/ItsMeVikash/dispatchguard/actions/runs/50316059393) failed on Windows because `tests/conformance/test_contract_hashes.py` omitted an explicit encoding when reading UTF-8 vectors. Existing local Rust and Python suites pass. PRD sections 15, 17, and 19 require evidence-based testing and release claims; [ADR-0008](../../../../docs/adr/0008-first-wheel-matrix.md) fixes the initial platform matrix.

## Goals / Non-Goals

**Goals:**

- Make the vector loader portable by specifying UTF-8 explicitly.
- Require the complete Rust workspace suite and complete Python suite against the clean-installed wheel on each existing matrix target.
- Exercise the feature-gated panic containment test on each target with an isolated test-only build.
- Publish a concise readiness review based on the actual PRD, source, tests, and current CI evidence.

**Non-Goals:**

- Implement missing P0 controls, change the three hash domains, change FFI or adapter behavior, extend the wheel matrix, add dependencies, or create a production release.
- Run coverage-guided fuzz campaigns, advisory scans, or benchmarks inside every wheel job. Their evidence remains separately reported.

## Decisions

1. **Decode shared vectors explicitly as UTF-8.** The contract vector test uses `Path.read_text(encoding="utf-8")`, matching the existing canonical vector test. This fixes the identified Windows collection failure without relying on process-wide `PYTHONUTF8`, locale changes, or lossy decoding. The shared JSON and expected digests remain unchanged.
2. **Use the existing three wheel targets as the full-test gate.** Each job runs `cargo test --workspace`, builds and clean-installs the normal wheel, then runs `pytest -q` over the repository. That naturally includes current FFI, conformance, security, and fault tests. Preserve zero-invocation and unknown-outcome assertions; do not skip a test to obtain a green platform.
3. **Test panic containment with a separate feature build.** After normal-wheel tests, build the `fault-injection` feature variant into a separate output directory, install it in an isolated test environment, and run `tests/ffi/test_panic_injection.py` with a check that the feature is actually present. Avoid the existing skip becoming a false positive. This wheel is never uploaded or represented as a release artifact. A separate build is necessary because `pytest -q` against the normal wheel skips the feature-gated test.
4. **Report readiness by evidence category.** Update `docs/validation.md`, the contract verification record, README status text where needed, and `openspec/project.md` only after CI evidence is known. Add a public readiness review mapping implemented, partial, and missing FR-001–FR-016/FR-022 controls, security and reliability limits, local performance measurements, and PRD section 17 release blockers. Distinguish planned work from observed regressions. Do not use a prior green walking-skeleton matrix as proof for the current binary.

**FFI boundary:** Only existing compiled features and tests change; no production value crosses a new boundary. Normal and feature-gated wheels use the existing PyO3 GIL release, off-loop journal calls, typed error mapping, and panic classification. Core and binding behavior remain unchanged. [ADR-0005](../../../../docs/adr/0005-ffi-errors-panics-and-gil.md) governs panic behavior; [ADR-0008](../../../../docs/adr/0008-first-wheel-matrix.md) governs platform claims. No new ADR is needed.

## Risks / Trade-offs

- **Full suites may expose platform-specific failures** → Treat each as a finding, fix the actual portability problem, and keep the platform unclaimed until green.
- **Feature-gated wheel could enter distribution by mistake** → Use an isolated output path and environment; never upload it as a release artifact.
- **Longer CI duration** → Keep fuzz campaigns and benchmarks outside the wheel matrix; measure actual job time before optimizing.
- **A green matrix may be overread as enterprise readiness** → The review names missing approvals, JSON Schema validation, deadlines, concurrency/output limits, drift, MCP/framework adapters, license, threat model, release supply-chain work, and Gates C/E separately. The PRD and README continue to prohibit a production-ready claim.
- **Local advisory checks can fail due to sandbox cache locks** → Record the environment distinction and rely on a separately reproducible audit command rather than conflating tool access failure with a dependency vulnerability.

## Migration Plan

No runtime data or API migration is required. Run the revised matrix on a pushed commit, inspect all three job logs, then update dated validation evidence. If a platform remains red, retain the failure in the public review and do not archive the change as fully validated. Rollback consists of reverting the CI/test/documentation commit; it does not affect journals or public APIs.

## Open Questions

No blocking design choice remains for this scoped change. Selection of a release license, policy/approval model, input resource limits, and later adapter behavior belong to subsequent owner-approved work.
