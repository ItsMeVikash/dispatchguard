# Release candidate and publication review

This is a preparation procedure for FR-022 and PRD §§17 and 19. No package has been uploaded, and this repository is not ready for production tool execution.

## Candidate identity

The `wheels` workflow builds one ordinary `abi3-py311` wheel per claimed OS and a source distribution, then tests the wheels under normal CPython 3.11–3.15. It keeps the panic-injection wheels as separate test artifacts. On a `master` push, a separate job creates SPDX 2.3 shipped views and attests each candidate, each shipped view, and each candidate/view relationship. Its OIDC permission cannot publish to PyPI. The `quality` and `fault-campaign` workflows are also required for the exact commit.

The source-tree inventory must cover Rust, Python runtime and optional dependencies, development and test tools, and all pinned Dataoad and MCPHub benchmark transitives. The quality workflow generates and retains the raw source SPDX artifact and blocks on failed schema or machine-verifiable content checks. It does not load `release/source-license-review.json`, which is intentionally absent while human review is incomplete. Before candidate promotion, review every package, including benchmark-only packages; record its SPDX identifier, name, version, declared license, HTTPS evidence reference, reviewer, and review date. The release validator overlays those reviewed declarations on the exact retained inventory and checks the SHA-256 of the resulting canonical package claims. Changes to a package, version, declared license, source class, reference, or checksum require a new review. Syft's run timestamp and document namespace are excluded from that review fingerprint. `NOASSERTION` left after review, missing evidence, a changed package set, or a candidate shipped view containing benchmark-only packages blocks promotion. Development CI success does not approve a release.

The review JSON has `schema: 1`, `reviewer`, `reviewed_at`, `package_set_sha256`, and a `packages` object keyed by the source SPDX IDs. Each entry contains `name`, `version`, `license`, and an HTTPS `evidence` URL. Begin with the retained unreviewed source artifact from the quality run. After independently checking each license, add the record, apply reviewed declarations to a copy of that exact artifact with `apply_reviewed_licenses`, and calculate its fingerprint using `package_set_digest` in `tests/benchmarks/validate_candidate_sbom.py`. Store that fingerprint in the review record and run the validator on the raw artifact; the validator applies the reviewed declarations in memory before checking the fingerprint. The overlay may fill only scanner-unknown licenses and rejects a review that conflicts with a known declaration or package identity. This review record is not yet present.

The prepared tag gate accepts only a protected stable `vX.Y.Z` tag matching `pyproject.toml`, with the tagged commit already on `master`. It resolves the Git tag ref and annotated object through GitHub's Git API, requires `verification.verified=true` with `reason=valid` and a present signature, and checks that the object and local tag ref target the exact tested commit. Lightweight, unsigned, partially verified, or mismatched tags fail. It requires successful `quality`, `wheels`, and `fault-campaign` push runs for that exact commit. It downloads those runs' candidate files, checks the reviewed source inventory and per-artifact shipped views, and verifies signed artifact/SBOM attestations against the commit. A digest mismatch blocks publication. These checks have not yet run in GitHub CI for this change.

## External trust setup

Before enabling publication, the repository owner must configure and independently verify:

1. A GitHub ruleset that protects matching stable version tags and reports `GITHUB_REF_PROTECTED=true` for them. The release tag itself must be a GitHub-verified signed annotated tag, not a lightweight tag.
2. A `pypi` GitHub environment that requires a reviewer and limits deployment to the intended protected tags. Record the reviewer rule and tag restriction, not merely the environment name.
3. A PyPI pending trusted publisher for owner `ItsMeVikash`, repository `dispatchguard`, workflow `release-pypi.yml`, environment `pypi`, and the intended project name. Verify the exact identity in PyPI settings. No API token belongs in the workflow.
4. The repository variable `PUBLISH_ENABLED=true` only after the controls above and all release evidence are reviewed. Its default absence keeps the publish job skipped.

On 2027-01-02, owner-provided PyPI settings showed pending project `dispatchguard` bound to `ItsMeVikash/dispatchguard`, workflow `release-pypi.yml`, and environment `pypi`. Owner-provided GitHub settings, confirmed after refresh, showed the `pypi` environment with required reviewer `ItsMeVikash`, administrator bypass disabled, and a selected `v*` deployment-tag rule. Self-review is allowed. This verifies the external publisher identity and environment settings, not the separate protected-tag ruleset or a signed-tag release run. The pending PyPI entry has not created or reserved the project; no upload has occurred.

## Gate C/E reviewer decision

The version-bound `release/evidence-flags.json` contains declared `gate_c_passed` and `gate_e_passed` booleans. Both are currently false. They are CI inputs, not evidence that the PRD thresholds have been met. The protected-environment reviewer must inspect the underlying reports before approving the job:

- **Gate C:** three independent developers integrate the library without changing their framework or tools. Each completes within one working day, and at least two state they would keep it in production. Integration needing framework changes or tool rewrites is a stop or pivot result.
- **Gate E:** a clear majority of the Gate C participants prefer the library form over a gateway or upstream framework features. Preference for framework-native features is a pivot result.

Record each participant's integration start/end, tool and framework changes, retention answer, form preference, source report, and reviewer decision. A reviewer must reject a release if either flag is true but these reports are absent, incomplete, or below the fixed threshold. The reviewer also checks that PRD §17's threat model, limitation statements, stable evidence tables, benchmark raw results, dependency and license review, SBOM, current-version/platform CI evidence, and external publishing controls are complete. Approval is a human decision against the reports; CI does not measure these participant outcomes.

No tag push or PyPI/TestPyPI upload is part of this change. The [readiness assessment](readiness-assessment.md) remains the status record.
