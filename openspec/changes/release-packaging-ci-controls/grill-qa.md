# Release packaging and CI controls: decision record

This record locks material choices for the `release-packaging-ci-controls` OpenSpec change. The proposal, design, specs, and tasks must follow these answers. PRD §17 and FR-022 remain authoritative; this record does not authorize package publication or implementation.

## Q1. Release license

**Question:** Which license should DispatchGuard use?

**Recommendation:** Apache-2.0, the existing candidate in `openspec/project.md` and the compatibility target in `docs/dependencies.md`.

**Locked answer:** Use Apache-2.0.

**Drafting consequence:** Scope a top-level Apache-2.0 `LICENSE`, compatible package metadata, and dependency/license review. Do not treat the license choice as evidence that other PRD §17 release criteria have passed.

## Q2. Publication boundary

**Question:** Should this change upload a package or prepare a gated trusted-publishing path?

**Recommendation:** Prepare and verify the repository workflow and document the external PyPI trusted-publisher setup, without uploading until the remaining PRD §17 and Gate C/E evidence is complete.

**Locked answer:** Prepare and verify; no upload yet.

**Drafting consequence:** The change may add a restricted publication workflow and local/CI dry-run checks, but no task may publish to PyPI or TestPyPI. A repository workflow alone does not prove PyPI-side trusted-publisher configuration; report that external status separately and do not mark the PRD §17 publishing criterion met without evidence.

## Q3. Dependency inventory breadth

**Question:** What should the release SBOM cover?

**Recommendation:** Inventory shipped artifact dependencies and optional extras, with test-only comparators separately labeled.

**Locked answer:** Include all development, test, and benchmark dependencies together.

**Drafting consequence:** The inventory must cover all of these dependency classes. The presentation of shipped versus non-shipped relationships needs a follow-up decision so the SBOM does not imply that benchmark tools are inside the wheel.

## Q4. Shipped-dependency distinction

**Question:** How should the all-inclusive dependency inventory identify what actually ships?

**Recommendation:** One complete source-tree SBOM plus an artifact-specific shipped-dependency view derived from it.

**Locked answer:** Complete SBOM plus shipped view.

**Drafting consequence:** Include runtime, optional, development, test, and benchmark dependencies in the source-tree inventory; separately verify and publish the shipped view for each candidate distribution. Label dependency classes and never describe test-only tools as wheel contents.

## Q5. Python version coverage

**Question:** Which Python versions should this slice claim and test?

**Recommendation:** Keep the supported claim at Python 3.11 until later versions pass clean-install integration evidence.

**Locked answer:** Add every current 3.11+ stable release to CI now.

**Drafting consequence:** The [Python developer guide](https://devguide.python.org/versions/) and [Python 3.15 release page](https://www.python.org/downloads/release/python-3150/) identify 3.11, 3.12, 3.13, 3.14, and 3.15 as current stable release lines as of this decision. Plan normal-interpreter clean-install integration jobs for each on the claimed platforms, including optional adapters where dependencies resolve. Do not claim a version supported until its job passes. Free-threaded Python remains outside the v1 claim under `AGENTS.md` §6.

## Q6. Publication trigger

**Question:** How should the prepared PyPI workflow be triggered after release approval?

**Recommendation:** Manual dispatch from a protected release tag with environment approval.

**Locked answer:** Automatic on version tag push.

**Drafting consequence:** Plan a version-tag trigger; do not push a tag or upload in this change. The approval and evidence guard on that automatic path needs a follow-up decision because Q2 forbids an upload now and PRD §17/Gates C and E remain open.

## Q7. Automatic publication guard

**Question:** What should block a premature upload after a version-tag push?

**Recommendation:** A protected `pypi` environment reviewer and release-evidence check before OIDC publishing permission is available.

**Locked answer:** Require reviewer and release-evidence gate.

**Drafting consequence:** The publish job must depend on a release-evidence gate and use the protected environment. Keep OIDC permission out of ordinary build/test jobs; Q21 permits a separate restricted candidate-attestation job. External GitHub environment protection and PyPI-side trusted-publisher settings require their own verification; do not mark them configured from workflow text alone. No tag push or upload belongs to this change.

## Q8. Gate C/E evidence representation

**Question:** How should the release-evidence gate represent PRD Gates C and E, which CI cannot measure itself?

**Recommendation:** A versioned evidence record with source links and human verification.

**Answer received:** Automated CI check of declared pass flags only.

**Locked interpretation after Q9:** The automated CI gate checks declared pass flags only; those flags are not evidence that PRD §19 thresholds were met. A protected-environment reviewer separately verifies underlying integration and preference evidence before approving publication. Readiness documents report a pass only from that reviewed evidence, never from flags alone.

## Q9. Human verification behind flags

**Question:** May CI check declared C/E flags while a protected-environment reviewer separately verifies underlying evidence?

**Recommendation:** Yes; retain the automation while requiring evidence review before a pass claim.

**Locked answer:** Yes: flags for CI, evidence verified by reviewer.

**Drafting consequence:** Use the minimal declared flags in the automated gate. Document the PRD §19 thresholds and reviewer responsibility. Do not invent an automatic measurement for participant outcomes or present a boolean flag as independent evidence.

## Q10. Blocking CI controls

**Question:** Should formatting, Clippy, Ruff, strict mypy, Rust license/advisory review, package metadata checks, and SBOM validation block pull requests and `master`?

**Recommendation:** Yes, retaining the existing wheel and fault suites.

**Locked answer:** Make all listed checks blocking.

**Drafting consequence:** Add these checks as required CI jobs, preserve existing wheel/fault coverage, and document exact commands and dependency/license review results. A failed or unavailable advisory check must not be reported as a pass.

## Q11. Release-boundary ADR

**Question:** Should this change record its durable license, SBOM, tag trigger, evidence/reviewer gate, and PyPI OIDC choices in a new ADR?

**Recommendation:** Yes, before implementation; the ADR does not authorize upload.

**Locked answer:** Create an ADR for the release boundary.

**Drafting consequence:** Draft ADR-0021 and update the ADR index in the proposal phase; seek owner approval for the ADR before treating the change as apply-ready. The ADR must retain PRD §17/§19 thresholds and distinguish configured versus merely prepared external controls.

## Q12. Python/platform test cross-product

**Question:** Should Python 3.11–3.15 clean-install integration run on every claimed OS?

**Recommendation:** Yes, a full 5×3 matrix over Linux x86_64, macOS arm64, and Windows x86_64.

**Locked answer:** Full 5×3 clean-install matrix.

**Drafting consequence:** Every claimed version/platform pair must install the candidate normal wheel and pass the required integration suite, including supported optional extras. A shared `abi3-py311` wheel may be built once per OS and tested under each minor version; no new platform or free-threaded claim follows from this choice.

## Q13. Optional adapter dependency compatibility

**Question:** If pinned MCP or Pydantic dependencies fail on Python 3.15, should this change stop or update and re-probe them?

**Recommendation:** Keep the job red and use a separate adapter-compatibility change before claiming support.

**Locked answer:** Update and re-probe compatible adapter dependencies in this change.

**Drafting consequence:** The proposal must allow a bounded compatibility update for the optional official MCP SDK and Pydantic AI packages if the 5×3 matrix proves it necessary. Re-run their hook, transport, safety, fault, security, and evidence-table tests; review ADR-0015/0019 and affected adapter docs. Do not silently widen version ranges or weaken a guard to make the matrix pass. Any actual dependency update must use verified current releases and license review.

## Q14. SBOM format

**Question:** Which machine-readable format should the source-tree inventory and shipped view use?

**Recommendation:** SPDX 2.3 JSON for both, with package relationships and hashes.

**Locked answer:** SPDX 2.3 JSON for both.

**Drafting consequence:** Generate and validate both views in SPDX 2.3 JSON, record which dependency class each package belongs to, and verify the artifact-specific view against the built distribution. [GitHub's SBOM attestation guidance](https://docs.github.com/en/actions/how-tos/secure-your-work/use-artifact-attestations/use-artifact-attestations) documents SPDX 2.3 verification; attestation/publishing status still requires actual workflow evidence.

## Q15. Candidate distribution types

**Question:** Should this slice prepare wheels and a source distribution (`sdist`)?

**Recommendation:** Build and inspect both, then verify clean installation/source build without publishing.

**Locked answer:** Prepare and verify wheels plus sdist.

**Drafting consequence:** Check Apache-2.0 license metadata and files in both formats, ensure test-only benchmark/fault helpers are absent from release artifacts, and retain exact hashes for the candidates that pass release checks. No upload is authorized by this answer.

## Q16. Candidate artifact attestations

**Question:** Should candidate wheels, sdist, and shipped SBOM receive verifiable build/SBOM attestations?

**Recommendation:** Yes, with CI verification against exact artifact hashes.

**Locked answer:** Attest and verify candidate artifacts.

**Drafting consequence:** Add candidate provenance and SBOM attestation/verification tasks using restricted workflow permissions as clarified in Q21. Keep build and publication identities separate. An attested candidate is not a published package, a PyPI trusted-publisher configuration, or evidence that Gate C/E passed.

## Q17. External trust configuration

**Question:** Must PyPI's pending trusted publisher and GitHub's protected `pypi` environment be configured before this change is complete, without uploading?

**Recommendation:** Yes; repository workflow text alone is insufficient evidence.

**Locked answer:** Require external configuration evidence for completion.

**Drafting consequence:** Add an explicit external-configuration verification task and record the exact PyPI publisher identity and GitHub environment protection status. If access is unavailable, report the change blocked and leave PRD §17's trusted-publishing criterion open. Configuration does not authorize a tag push or package upload.

## Q18. Publish tag identity

**Question:** Which version tags should trigger the future publish workflow?

**Recommendation:** Protected stable `vX.Y.Z` tags matching `pyproject.toml`, with the tagged commit on `master`.

**Locked answer:** Protected matching stable `vX.Y.Z` tags.

**Drafting consequence:** The release gate verifies tag syntax, exact package-version match, and `master` ancestry before artifact promotion. The environment reviewer and PRD evidence checks remain required. Pre-release and arbitrary `v`-prefixed tags do not publish in this slice.

## Q19. Copyright holder

**Question:** What holder name should appear in the Apache-2.0 notice and package metadata?

**Recommendation:** Use the actual legal owner rather than infer one from the repository's author metadata.

**Locked answer:** Vikash Kumar.

**Drafting consequence:** Use this exact holder name in any copyright notice and the package's maintainer/author metadata where appropriate. Keep the Apache-2.0 standard license text intact and verify the notice's year and placement when drafting artifacts.

## Q20. Adapter code contingency

**Question:** If a newer MCP or Pydantic release needs adapter code changes for Python 3.15, should those changes stay in this slice?

**Recommendation:** Allow narrow compatibility fixes with full safety retesting, while separating semantics changes.

**Locked answer:** Stop and create a separate adapter change if code changes are needed.

**Drafting consequence:** This change may update and re-probe bounded optional dependency versions only if existing adapter code and safety behavior pass. If compatibility requires adapter source changes, stop the affected work, create a separately approved OpenSpec change, and leave the unsupported matrix cell unclaimed/red until that work passes. No execution-state or retry-semantic change belongs in this packaging proposal.

## Q21. Candidate attestation OIDC scope

**Question:** May a separate restricted candidate-attestation job receive `id-token: write` while ordinary build/test jobs receive none?

**Recommendation:** Yes; the attestation job has no PyPI environment or upload step.

**Locked answer:** Allow a separate OIDC attestation job.

**Drafting consequence:** Scope OIDC permission to the attestation job and the independently gated future publish job only. Attestation permission does not imply PyPI publishing authority. Verify workflow permissions and artifact digests in CI.

## Q22. External comparator transitive inventory

**Question:** Does the complete benchmark dependency inventory include transitive dependencies of pinned external Dataoad and MCPHub revisions?

**Recommendation:** Yes, from their pinned lockfiles, labeled benchmark-only.

**Locked answer:** Include pinned comparator transitive dependencies.

**Drafting consequence:** The source-tree SPDX generator must verify the exact comparator revisions and ingest their lockfile-resolved transitive dependencies. If a pinned source or lockfile is unavailable, mark the inventory incomplete and block candidate promotion. None of those comparator dependencies belongs in the artifact-specific shipped view.

## Q23. Dataoad comparator lock

**Question:** The pinned Dataoad revision has no committed dependency lockfile; how should its transitive benchmark dependencies be captured?

**Recommendation:** Resolve them in an isolated Python 3.11 environment and record an exact hash-pinned comparator lock for that revision.

**Locked answer:** Create a hash-pinned Dataoad comparator lock.

**Drafting consequence:** Verify the pinned Dataoad source manifest, create and review a reproducible test-only lock with package hashes, and have the source-tree SPDX generator reject missing or changed pins. MCPHub continues to use its pinned committed `pnpm-lock.yaml`. Until the Dataoad lock exists and verifies, candidate promotion remains blocked.

## Q24. Source-inventory license gate

**Question:** Should an unreviewed benchmark-only or development-only dependency license block candidate promotion?

**Recommendation:** Gate shipped/runtime and CI-used licenses while disclosing other unreviewed entries.

**Locked answer:** Gate every source-inventory license, including all MCPHub transitive packages.

**Drafting consequence:** A `NOASSERTION` license in any source-inventory package is a blocking unresolved item until independently reviewed and recorded. Do not treat a lockfile scan as a license review or mark PRD §17 complete merely because the SPDX schema validates. The full MCPHub dependency set remains in scope; no candidate promotion is allowed until its licenses are resolved or the approved scope changes.

## Q25. Signed release tags under PRD §12.2

**Question:** The protected stable-tag decision did not say how the PRD's signed-tag release requirement is enforced. Should the gate require an annotated tag that GitHub marks `verification.verified=true`, reject lightweight or partially verified tags, and confirm it points to the tagged commit?

**Recommendation:** Require GitHub-verified signed annotated tags and the exact target-commit check, alongside the protected-ref rule.

**Locked answer:** Require GitHub-verified signed annotated tags.

**Drafting consequence:** The release gate reads the tag ref and annotated tag object through GitHub's Git API. It rejects a ref that points directly to a commit, a non-`valid` verification result, a missing signature, or an object target different from the tested commit. Update ADR-0021, the design/spec, release procedure, and deterministic gate tests. No tag creation or push is authorized by this answer.

## Q26. Human license review gate timing

**Question:** The `641a0b9` quality run generated and validated the complete source SPDX inventory but failed because the package-by-package review record is absent. Should pull-request and `master` CI keep SPDX generation and schema validation blocking while moving the human review of every package to release-candidate promotion?

**Recommendation:** Yes. Retain the complete inventory and its blocking machine checks on every change; require the exact-inventory review of every source package, including benchmark-only transitives, before a candidate can be promoted. A missing review must never allow a release.

**Locked answer:** Move human review gate to release promotion.

**Drafting consequence:** Quality CI retains an unreviewed source SPDX artifact and passes only if generation and schema checks pass. The release tag path requires the reviewed record, overlays reviewed declarations on that exact raw inventory, and validates its package-set digest and per-package evidence before any publish job. Keep the complete review requirement from Q24 and PRD §17, distinguish development CI success from release readiness in docs, and test that an unreviewed source inventory can pass quality CI but cannot be promoted.
