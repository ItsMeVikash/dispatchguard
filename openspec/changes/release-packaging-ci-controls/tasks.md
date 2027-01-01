## 1. Release inputs and licensed metadata

- [x] 1.1 Verify current maturin/PyO3 metadata support, SPDX tooling, GitHub attestation action revisions, PyPI trusted-publisher requirements, and Python 3.11–3.15 availability against official sources; record selected versions, licenses, and justification in `docs/dependencies.md` before adding test or release tooling. Apply ADR-0021 and FR-022.
- [x] 1.2 Add the standard Apache-2.0 `LICENSE` with the owner-approved Vikash Kumar notice; check the text and date against ADR-0021 and the `release-distribution-integrity` spec.
- [x] 1.3 Complete `pyproject.toml` SPDX license, license-file, README, URL, author, Python, and wheel metadata without widening support claims before CI evidence; verify the bound optional dependencies remain accurate.
- [x] 1.4 Extend `tests/benchmarks/check_wheel.py` or a tightly scoped release-artifact checker to inspect ordinary wheel and sdist metadata, license contents, source-build/install behavior, and exclusion of fault/benchmark/reference features; add a failing fixture for each prohibited leak.

## 2. SPDX inventories and candidate identity

- [x] 2.1 Create a test-only hash-pinned Dataoad comparator lock for its exact revision, then add a source-tree SPDX 2.3 JSON generator covering Rust, Python runtime, optional, development, test, and benchmark dependency classes including that lock and MCPHub's exact pinned `pnpm-lock.yaml`, with versions, licenses, relationships, comparator revisions, and source commit; fail if a pinned lockfile is unavailable and keep the generator out of shipped wheels.
- [x] 2.2 Add an artifact-specific SPDX 2.3 shipped-view generator for each ordinary wheel and sdist with SHA-256 candidate identity; distinguish embedded components from external optional dependencies under ADR-0021.
- [x] 2.3 Add schema/content validation, exact-inventory license review binding for every source package (including benchmark-only transitives), and wheel/sdist comparison tests proving a non-shipped benchmark package, absent or unreviewed license, unresolved dependency, or mismatched hash blocks candidate promotion.
- [x] 2.4 Add a candidate attestation/verification CI job for exact wheel, sdist, and shipped-SBOM digests using only the job-scoped OIDC and attestation permissions from ADR-0021; test a changed artifact digest fails verification.

## 3. Blocking CI and Python support evidence

- [x] 3.1 Add a blocking CI quality job for `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, Ruff, strict mypy, and package metadata checks on pull requests and `master`.
- [x] 3.2 Add a blocking Rust license/advisory job for `cargo deny check && cargo audit`, with a recorded database update and an unavailable-database failure path; do not report an unavailable scan as clean.
- [x] 3.3 Expand `.github/workflows/wheels.yml` to clean-install ordinary wheels and run the complete Python, FFI, security, conformance, and fault suites under normal CPython 3.11–3.15 on each claimed Linux x86_64, macOS arm64, and Windows x86_64 target; preserve Rust workspace and feature-gated panic coverage. Apply the `walking-skeleton-delivery` delta spec and ADR-0007/0008/0021.
- [x] 3.4 Exercise official MCP minimum/latest and the pinned Pydantic optional suite in every selected version/platform cell; if a pin fails, verify and review a bounded replacement with unchanged adapter source and repeat hook, transport, evidence-table, conformance, fault, and `tests/security/` probes under ADR-0015/0019. Stop and create a separate approved adapter change if source edits are necessary. All 15 cells passed for `30a5cba`; the overall wheel run remains red on Windows artifact attestation.
- [x] 3.5 Preserve `.github/workflows/fault-campaign.yml` kill-recovery, 10,000-case panic, and four 10,000-run fuzz targets; verify no weakened or deleted safety test and retain zero-target assertions for denied, invalid, awaiting-approval, and guard-blocked calls.
- [x] 3.6 Under Q26, keep complete source SPDX generation/schema validation blocking in PR/`master` quality CI, move exact package-by-package human review to the release-candidate validator, and test that raw `NOASSERTION` inventory can pass development CI but cannot pass release promotion without a reviewed record. Preserve Q24's complete package scope and update release/readiness documentation. Local checks pass; the revised workflow still needs a push run.

## 4. Protected publication preparation

- [x] 4.1 Add a tag-triggered candidate gate that rejects non-stable, unsigned, unverified, or unprotected tags, version mismatches with `pyproject.toml`, commits outside `master`, failed required checks, or mismatched candidate digests; add deterministic pass/fail tests without pushing a tag. Resolve the PRD §12.2 signed-tag requirement before marking complete.
- [x] 4.2 Add the future publish job behind declared Gate C/E flags and the protected `pypi` reviewer environment; scope PyPI OIDC to that job and use no API token. Test workflow permissions and ensure ordinary build/test and candidate-attestation jobs cannot upload.
- [ ] 4.3 Verify and record the actual GitHub `pypi` environment reviewer protection and PyPI pending trusted-publisher binding to the exact repository, workflow, and environment. If access is unavailable, mark this task blocked and leave PRD §17 trusted publishing open; do not push a tag or upload.
- [x] 4.4 Document the reviewer procedure for PRD §19 Gate C/E evidence and confirm CI flags alone never mark either gate passed; add a flags-true/evidence-absent rejection case.

## 5. Documentation and validation

- [x] 5.1 Update `README.md` with licensed installation/source-build instructions, tested Python/platform claims only after green evidence, artifact verification, and the no-publication/no-production-ready boundary.
- [x] 5.2 Update `docs/dependencies.md` with exact selected release-tool and optional dependency versions, licenses, SBOM scope, and any bounded pin change; keep unsupported Python cells explicit.
- [x] 5.3 Update `docs/threat-model.md` and release instructions with candidate, OIDC, environment-review, flag, attestation, and artifact-integrity boundaries under ADR-0021; keep the existing execution and redaction limits.
- [x] 5.4 Update `docs/validation.md`, `docs/readiness-assessment.md`, `openspec/project.md`, and relevant adapter documentation with exact local/CI and external-configuration evidence; review `AGENTS.md` for conflict without changing its rules and keep `docs/PRD.md` frozen.
- [x] 5.5 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo deny check && cargo audit`, `maturin develop`, `pytest -q`, and `pytest tests/fault_injection tests/conformance -q`; also run Ruff, strict mypy, artifact/SBOM checks, and strict OpenSpec validation. Record failures and verified alternatives without weakening tests.
- [ ] 5.6 Collect green current-commit 5×3 wheel, optional adapter, candidate attestation, and fault-campaign results; verify the source and shipped SPDX views, wheel/sdist hashes, and external trust settings. Report any red cell or missing Gate C/E evidence as open, without claiming production readiness or publishing an artifact. The `641a0b9` wheel, four attestation, and fault runs passed; revised quality CI and external trust settings remain unverified.
