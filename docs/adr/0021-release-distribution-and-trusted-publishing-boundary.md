# ADR-0021: Release distribution and trusted publishing boundary

**Date**: 2026-12-31
**Status**: accepted
**Deciders**: Project owner

## Context

PRD §§12.2 and 17 require signed tags, a license and dependency review, SBOM, tested distributions, and trusted publishing. DispatchGuard has green execution-path wheel tests but lacks those release controls; Gates C and E remain unevaluated. The owner locked the release choices in the [OpenSpec decision record](../../openspec/changes/archive/2027-01-02-release-packaging-ci-controls/grill-qa.md). Release automation must not turn a declared gate flag or a successful build into an unsupported production claim.

## Decision

Use Apache-2.0 with Vikash Kumar attribution. Prepare ordinary wheels and an sdist with accurate metadata, a complete SPDX 2.3 source-tree inventory covering runtime, optional, development, test, and benchmark dependencies, and a separate verified shipped view for each candidate artifact. Attest candidate provenance and shipped SBOM against exact digests using a restricted OIDC attestation job; ordinary build/test jobs receive no OIDC permission.

Test normal CPython 3.11–3.15 on Linux x86_64, macOS arm64, and Windows x86_64 before claiming each version/platform pair. Optional dependency pins may change only after license and adapter hook, transport, conformance, fault, and security probes pass with existing adapter source. Adapter source changes require a separate proposal. Keep free-threaded Python outside v1 claims.

A future PyPI workflow is triggered by protected stable `vX.Y.Z` tags matching package metadata and a `master` commit. The gate also requires a GitHub-verified signed annotated tag whose object points to that exact tested commit; lightweight, unsigned, partially verified, or mismatched tags fail closed. Before publication it requires candidate checks, declared Gate C/E flags, and a protected `pypi` environment reviewer who verifies the actual PRD §19 integration and preference evidence. Only that publish job may use the PyPI-bound OIDC identity; the PyPI pending publisher and GitHub environment protection must be verified externally. This change prepares and verifies the path without pushing a tag or uploading a package. Flags alone never establish a gate pass.

## Alternatives Considered

### Wheel-only packaging with a shipped-only inventory

- **Pros**: Smaller validation and inventory scope.
- **Cons**: Leaves source-build contents unverified and omits development, test, and benchmark dependency provenance requested by the owner.
- **Why not**: The owner chose both candidate formats and a complete source inventory with a distinct shipped view.

### Manual or ungated tag publication

- **Pros**: Manual publication offers simple control; ungated tags offer simple automation.
- **Cons**: Manual dispatch differs from the selected workflow; ungated tags could upload before PRD evidence review.
- **Why not**: The owner chose an automatic protected-tag trigger with reviewer and release-evidence gates.

### Treat CI pass flags as Gate C/E evidence

- **Pros**: Easy to automate.
- **Cons**: Cannot establish independent integration time, retention intent, or participant preference under PRD §19.
- **Why not**: The owner clarified that flags control CI while a human verifies the underlying evidence.

## Consequences

### Positive

- Candidate contents, dependency scope, provenance, and version/platform support become reviewable from concrete artifacts and checks.
- PyPI publication authority is isolated from ordinary tests and candidate attestation.

### Negative

- Fifteen version/platform cells and optional dependency probes increase CI time and maintenance.
- External PyPI and GitHub configuration is necessary before this release control can be marked complete.

### Risks

- A broad inventory could imply test-only components ship. Validate a separate artifact-specific shipped view against actual contents.
- A newer Python version may need adapter code changes. Keep that support cell blocked and open a separate approved change.
- A protected tag or pass flag could still be premature. The environment reviewer must inspect PRD §19 evidence; readiness reports only verified gates.
- A protected ref may still be unsigned. Verify the annotated tag signature and exact target through GitHub's Git API before selecting candidate artifacts.

This ADR extends [ADR-0007](0007-python-and-rust-version-policy.md) and [ADR-0008](0008-first-wheel-matrix.md). [ADR-0015](0015-trusted-official-sdk-mcp-transport.md) and [ADR-0019](0019-pydantic-ai-guarded-tool-boundary.md) continue to govern optional adapter behavior.
