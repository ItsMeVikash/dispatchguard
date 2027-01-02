## Context

The [proposal](proposal.md) addresses FR-022 and [PRD §§17, 19](../../../../docs/PRD.md). Today `pyproject.toml` has minimal metadata, there is no `LICENSE` or SBOM, and the wheel/fault workflows do not enforce every local quality and dependency check. The existing `abi3-py311` wheel matrix covers Python 3.11 on Linux x86_64, macOS arm64, and Windows x86_64. [The decision record](grill-qa.md) fixes the license, full Python 3.11–3.15 matrix, inventory breadth, publication guard, and no-upload boundary. The [project context](../../../project.md), [ADR-0007](../../../../docs/adr/0007-python-and-rust-version-policy.md), [ADR-0008](../../../../docs/adr/0008-first-wheel-matrix.md), and future ADR-0021 govern the release boundary.

## Goals / Non-Goals

**Goals:** Produce licensed, inspectable wheels and sdist; a complete SPDX 2.3 source inventory and artifact-specific shipped views; verified candidate hashes and attestations; blocking quality/security CI; clean-install evidence for every proposed Python/platform pair; and a configured, reviewer-gated PyPI trusted-publisher path that cannot pass on declared flags alone.

**Non-Goals:** Uploading to PyPI or TestPyPI, pushing a release tag, completing Gate C/E participant studies, changing tool execution semantics or adapter source, claiming free-threaded Python, extending wheel platforms, or declaring production readiness.

## Decisions

### Licensed distribution and metadata

Add the standard Apache-2.0 license with Vikash Kumar attribution. Declare the SPDX license expression and license files using metadata supported by the verified maturin version; include README, Python floor, project URLs, and accurate classifiers. Build ordinary wheels and an sdist, inspect their metadata and file lists, then clean-install a wheel and build/install from the sdist in isolated environments. Exclude `reference/`, benchmark fixtures, fault-only native features, and development utilities from the installed package. A wheel-only plan would leave source-build contents and license delivery untested.

### Inventory and candidate identity

Use SPDX 2.3 JSON for two related outputs: a source-tree inventory covering Rust, Python runtime, optional, development, test, and benchmark dependencies, including transitive dependencies from MCPHub's exact pinned `pnpm-lock.yaml` and a newly generated hash-pinned Python comparator lock for the exact Dataoad revision; and a shipped view per candidate artifact with only components represented by that artifact. Record package relationships, versions, licenses, hashes, tool versions, comparator revisions, and the source commit. A missing pinned comparator source or lockfile makes the inventory incomplete and blocks promotion. A validator compares the shipped view with wheel/sdist contents and flags a test-only component presented as shipped. This preserves the owner's broad inventory choice without confusing build-time or benchmark dependencies with wheel runtime contents. Keep generation tools out of normal package dependencies; verify their licenses and exact versions before selection.

The owner additionally requires every source-inventory license, including all MCPHub transitive packages, to pass review. Lockfile scanning alone is not evidence of a reviewed license. A separate review record binds each package SPDX identifier, declared license, and evidence reference to the SHA-256 of the canonical package claims (identity, version, license, source class, references, and checksums). The SPDX document itself still records source commit and is retained as a CI artifact; Syft's changing creation timestamp and namespace do not invalidate an otherwise identical package review. Candidate validation rejects `NOASSERTION`, an absent or mismatched review, and an invalid evidence reference. A changed package set invalidates the record until it is reviewed again. This intentionally leaves candidate promotion blocked while any of the complete inventory remains unresolved.

Under [Q26](grill-qa.md), pull-request and `master` CI generate and schema-check the raw source inventory without loading the human review record. The release tag path requires that record, applies reviewed declarations to the exact raw inventory in memory, and verifies its digest, package identities, licenses, and evidence before candidate promotion. A missing or stale record blocks release while machine-validated development CI can pass. This timing refinement preserves the complete review scope and ADR-0021's promotion boundary.

Build candidates from a pinned commit and retain SHA-256 digests. Use a dedicated GitHub attestation job for build provenance and the shipped SBOM, verify its predicates and artifact digests in CI, and give that job only its required OIDC/attestation permissions. Ordinary build/test jobs have no `id-token: write`; the future publish job receives that permission separately. A shared OIDC permission on the entire workflow would widen the trust boundary.

### Python and quality matrix

Build the existing `abi3-py311` wheel target per OS, then clean-install and run the full required Python, FFI, security, conformance, and fault suite under normal CPython 3.11, 3.12, 3.13, 3.14, and 3.15 on each of the three claimed OS targets. Run supported MCP minimum/latest and pinned Pydantic optional suites for each pair; keep the feature-gated panic wheel separate from release artifacts. Preserve the dedicated kill-recovery, 10,000-case panic, and fuzz campaigns. A version/platform pair becomes a support claim only after its own green evidence. One-version testing would not support the requested 3.11–3.15 claim.

Add blocking pull-request and `master` checks for `cargo fmt`, Clippy, workspace tests, `cargo deny`, `cargo audit`, Ruff, strict mypy, package metadata, raw SBOM generation/schema/content, and release-artifact exclusion. Dependency review includes Rust lockfile and resolved optional Python sets; the package-by-package human source-license review blocks release promotion rather than each development push. An unavailable advisory database fails the check and is reported as unavailable, not clean. If an optional dependency pin fails on a newer Python, test a bounded, license-reviewed update with existing adapter code and all relevant hook/transport/security/fault probes. If code changes are necessary, stop and open a separate adapter proposal; do not weaken the matrix or execution safeguards.

### Protected tag promotion and human evidence

The later publication path listens only for protected stable `vX.Y.Z` tags. PRD §12.2 also requires a signed tag: resolve the Git tag ref to an annotated object, require GitHub's verification result to be `verified=true` with a valid signature, and require the object to target the exact tested commit. Before any publish job, verify exact `pyproject.toml` version equality, tagged-commit ancestry on `master`, candidate digests, all blocking checks, and declared Gate C/E pass flags. Those flags are automation inputs only. The `pypi` GitHub environment must require a reviewer who inspects the underlying three independent integration reports and participant preferences against PRD §19 before approval. The job uses a PyPI pending trusted publisher bound to the exact repository, workflow, and environment; it has no API token. Creating the workflow alone is insufficient: record GitHub environment protection and PyPI-side publisher configuration as external evidence. No tag is pushed and no upload is run in this change. An automatic ungated tag upload would allow a release before the fixed PRD thresholds are met.

### Runtime and FFI boundary

No core, journal, binding, Python invocation, result, permit, or adapter behavior crosses a new boundary. Rust remains synchronous and free of unsafe code; PyO3 retains GIL release for disk work and existing typed, redacted error and panic handling. The journal-before-dispatch, unknown, replay guard, approvals, and MCP `isError` evidence tables are unchanged. Optional dependency pin changes require renewed adapter probes and documentation, but no source modification here. Packaging checks must catch any fault or benchmark native feature exposed in ordinary wheels.

## Risks / Trade-offs

- **15 version/platform combinations and optional extras increase CI cost** → Build a candidate wheel once per OS where possible, then run isolated version installs; retain all required green cells.
- **Python 3.15 may expose incompatible optional dependencies** → Re-probe bounded package updates; block the support claim and open a separate change if adapter code must move.
- **Source inventory may misstate shipped contents** → Maintain an artifact-specific shipped view and compare it to the actual distribution.
- **Attestation OIDC could be mistaken for publish authority** → Separate attestation and publication jobs, permissions, environments, and digests.
- **Declared Gate C/E flags can be false or stale** → Require the protected-environment reviewer to verify underlying evidence; report gate status from reviewed records, not flags.
- **External PyPI or GitHub configuration may be inaccessible** → Leave the change and PRD §17 criterion incomplete until the exact publisher and environment settings are verified.

## Migration Plan

Add license/metadata and candidate checks, then the expanded CI matrix and SBOM/attestation jobs. Prepare the protected tag workflow and configure its external PyPI/GitHub trust settings without creating a tag or uploading. Keep candidate artifacts separate from fault and benchmark builds. Update README, dependency policy, validation, readiness, release instructions, and security boundaries with actual evidence. Revert workflow/metadata edits if the candidate checks fail; do not roll back execution data or change journal schema.

## Open Questions

The exact SBOM generator, attestation action revisions, and compatible maturin metadata support require version/license verification before implementation. PyPI project-name availability and the account's ability to create a pending publisher must be verified. The Python 3.11–3.15 matrix may expose dependency compatibility that cannot be resolved within this scope. ADR-0021 must be written, indexed, and accepted before apply; the owner's approval of its direction does not replace review of its final text.
