## Why

The tested P0 execution paths still lack the distribution and supply-chain controls required by [PRD §17](../../../../docs/PRD.md) and FR-022: a release license, complete package metadata, SBOM, trusted publishing, and enforced CI checks. This slice prepares verifiable release candidates without treating the current build or its open [Gate C/E](../../../../docs/PRD.md) evidence as production readiness; see the [project context](../../../project.md), [readiness assessment](../../../../docs/readiness-assessment.md), and [locked decisions](grill-qa.md).

## What Changes

- Add the owner-selected Apache-2.0 license with Vikash Kumar attribution, review dependency licenses, and complete Python distribution metadata. Build and inspect ordinary wheels and an sdist without uploading either.
- Generate and validate SPDX 2.3 JSON for the complete source dependency inventory, including development, test, benchmark, and optional dependencies, and a separate artifact-specific shipped view. Record candidate hashes and attest and verify the wheels, sdist, and shipped SBOM.
- Make formatting, Clippy, Ruff, strict mypy, Rust license/advisory review, metadata, and source SBOM generation/schema checks blocking on pull requests and `master`. Keep the separately reviewed license record for every source package as a release-promotion gate under [Q26](grill-qa.md), so a missing human review does not make development CI fail. Preserve the existing wheel, fault, panic, fuzz, and conformance gates. Expand normal-interpreter clean-install integration to Python 3.11–3.15 on Linux x86_64, macOS arm64, and Windows x86_64; claim each pair only after it passes. Free-threaded Python is outside the claim.
- Prepare an automatic publish path for protected, GitHub-verified signed annotated stable `vX.Y.Z` tags whose version matches `pyproject.toml` and whose target commit is on `master`. Require declared release-gate flags, a protected `pypi` environment reviewer who verifies the underlying PRD §19 evidence, and PyPI OIDC trust. Verify the external GitHub/PyPI configuration before marking this change complete. No tag push or upload occurs in this change.
- If current optional MCP or Pydantic dependency pins fail on the expanded Python matrix, allow a bounded, license-reviewed dependency update only when the existing adapter code passes renewed hook, transport, security, fault, and conformance probes. Adapter source changes require a separate proposal.
- Update README, dependency, validation, readiness, installation, release, and security documentation to distinguish candidate evidence from actual publication and the still-open Gate C/E outcomes. Keep the PRD and `AGENTS.md` unchanged.

## Capabilities

### New Capabilities

- `release-distribution-integrity`: Licensed wheel/sdist metadata, complete and shipped SPDX inventories, candidate attestations, and gated trusted-publishing preparation.

### Modified Capabilities

- `walking-skeleton-delivery`: Expand the claimed Python-version/three-platform clean-install matrix and required CI quality gates while preserving evidence-based gate reporting.

## Impact

**User-visible outcome and scope:** A reviewer can inspect licensed release candidates, machine-readable dependency provenance, CI results, and a protected publication path. This covers FR-022 and PRD §§4, 15.2, 17, and 19. Gate C/E field studies, benchmark comparator parity, an actual package upload, P1/P2 work, and a production-ready claim are outside this change.

**Affected layers:** Packaging metadata, CI, release scripts, dependency pins if needed, and documentation change. The Rust core, PyO3 binding, Python invocation API, adapters, integrations, and `reference/` keep their execution semantics. If optional pins change, existing MCP/Pydantic integrations are re-probed without adapter source edits. Test-only SBOM and release tooling must not enter the normal wheel.

**Risks and invariant preservation:** A 5×3 matrix may expose unsupported optional dependencies; missing external OIDC/environment controls or a failed advisory check blocks completion. Broad source inventories must label non-shipped dependencies accurately, and declared Gate C/E flags cannot substitute for reviewer-verified evidence. The release workflow must not expose credentials or grant OIDC permission to ordinary test jobs. All [AGENTS.md §2](../../../../AGENTS.md) invariants remain in force: this change does not alter states, journal-before-dispatch, replay guards, effect classification, MCP `isError`, authorization, permits, approvals, redaction, hashing, FFI panic mapping, or safety claims. Candidate contents and release logs must preserve the secret-redaction boundary.

**ADR impact:** ADR-0021 is required for the selected license, dependency-provenance scope, protected automatic tag publication, and external trust boundary; it is approved and indexed. Q26 changes only when the already required complete human review is checked, so it does not change ADR-0021's candidate-promotion boundary. ADR-0007/0008 govern Python and wheel support and must be reviewed for the expanded matrix. ADR-0015/0019 must be reviewed if optional dependency pins change. No state-transition, retry, journal, hash format, approval-token, FFI/error, `DispatchPermit`, MCP protocol/error-code, Rust-version, or public invocation API change is proposed. Any adapter code or safety-semantics change requires a separate approved proposal.
