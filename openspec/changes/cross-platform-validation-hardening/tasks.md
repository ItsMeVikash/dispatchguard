## 1. Restore portable contract vectors (FR-012)

- [x] 1.1 Update `tests/conformance/test_contract_hashes.py` to decode the shared vectors explicitly as UTF-8, matching `test_canonical_json.py`. Preserve all accepted and rejected cases from the [delivery delta spec](specs/walking-skeleton-delivery/spec.md); do not alter expected hashes or enable a process-wide UTF-8 override to mask the issue.

## 2. Make the existing wheel matrix a complete test gate (FR-022; PRD §15, §17)

- [x] 2.1 Update `.github/workflows/wheels.yml` so each ADR-0008 target runs `cargo test --workspace` before wheel validation and full `pytest -q` after a clean normal-wheel install. Preserve FFI, security, fault, and conformance tests and fail each job if any test fails; refer to [design.md](design.md) and the [Gherkin scenarios](specs/walking-skeleton-delivery/spec.md).
- [x] 2.2 In `.github/workflows/wheels.yml`, build a separate `fault-injection` wheel for each target, clean-install it in an isolated test environment, assert the feature is present, and run `tests/ffi/test_panic_injection.py` without allowing its normal-wheel skip to count as a pass. Do not upload or publish this test-only wheel. Preserve ADR-0005 panic semantics across the existing PyO3 → core boundary; no production FFI behavior changes.
- [ ] 2.3 Inspect all three wheel job logs after a pushed run. Resolve each portability failure with a focused fix and corresponding regression assertion; do not skip or weaken security, fault, unknown-outcome, redaction, or zero-target-invocation cases to make CI green.

## 3. Publish evidence-based readiness status

- [x] 3.1 Add `docs/readiness-assessment.md` with a dated map of implemented, partial, and missing P0 FR-001–FR-016/FR-022 controls; distinguish observed defects from planned functionality, local measurements from cross-platform evidence, and release blockers from later Gates C/E. Refer to [grill-qa.md](grill-qa.md), PRD §15/§17/§19, and the [delta spec](specs/walking-skeleton-delivery/spec.md). Do not claim production readiness.
- [x] 3.2 Update `docs/validation.md` and `docs/verification-tool-contract-hashes.md` with the actual current-binary CI results and any remaining limitation. Do not reuse the older walking-skeleton green matrix as evidence for the new hashes.
- [x] 3.3 Update `README.md` and `openspec/project.md` status text only as required to match the observed three-platform result and readiness assessment. Keep the PRD frozen and preserve the prohibition on exactly-once, remote rollback, multi-replica deduplication, and prompt-injection protection claims.

## 4. Verify the scoped change

- [x] 4.1 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo deny check`, and `cargo audit`; use a writable advisory cache if the local sandbox cannot lock the default one. Record tool-access limitations distinctly from security findings.
- [x] 4.2 Run `maturin develop`, full `pytest -q`, `pytest tests/fault_injection tests/conformance -q`, Ruff, and strict mypy in Python 3.11; verify the fault-injection feature test in its separate build.
- [ ] 4.3 Run `openspec validate cross-platform-validation-hardening --strict`, verify the scenarios against CI logs and documentation, and record any platform still red as a blocker before proposing sync or archive.
