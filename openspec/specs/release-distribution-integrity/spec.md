# Release distribution integrity

## Purpose

Specify license, dependency, artifact, and trust controls for candidate distributions and future gated publication.

## Requirements

### Requirement: Licensed candidate distributions are inspectable

The project SHALL produce ordinary wheels and an sdist with Apache-2.0 license text, SPDX metadata, Vikash Kumar attribution, accurate Python and project metadata, and no fault-only or benchmark-only package contents. It SHALL verify metadata, file contents, source build, and clean installation before treating an artifact as a release candidate. Creating a candidate SHALL NOT upload it.

#### Scenario: Candidate wheel and sdist pass inspection
- **WHEN** the release candidate is built from a pinned commit
- **THEN** each ordinary wheel and the sdist contains the declared license and metadata, excludes test-only package features, and passes its clean-install or source-build check

#### Scenario: Fault or benchmark feature leaks into a candidate
- **WHEN** an ordinary distribution exposes a fault-injection or benchmark-only native feature
- **THEN** candidate verification fails and that distribution is not eligible for publication

#### Scenario: License metadata disagrees with distribution contents
- **WHEN** the Apache-2.0 declaration is missing or its license file is absent from a wheel or sdist
- **THEN** candidate verification fails before publication

### Requirement: Dependency provenance distinguishes source and shipped contents

The project SHALL generate valid SPDX 2.3 JSON for a complete source-tree dependency inventory covering runtime, optional, development, test, and benchmark dependencies, including transitive dependencies from a generated hash-pinned Dataoad comparator lock for its exact revision and MCPHub's exact pinned `pnpm-lock.yaml`, and an artifact-specific shipped view for each candidate distribution. It SHALL record versions, licenses, relationships, comparator revisions, and candidate hashes and SHALL verify the shipped view against the built artifact. A missing pinned comparator source or lockfile SHALL block candidate promotion. It SHALL NOT label non-shipped benchmark or test packages as installed runtime contents.

#### Scenario: Complete inventory and shipped view agree with a wheel
- **WHEN** a candidate wheel and its source-tree inventory are reviewed
- **THEN** the shipped SPDX view matches the wheel contents and identifies optional, development, test, and benchmark components separately

#### Scenario: A benchmark dependency is mislabeled as shipped
- **WHEN** the shipped view claims a comparator package absent from the candidate wheel
- **THEN** SBOM validation fails and the candidate is blocked

#### Scenario: Pinned comparator lockfile is unavailable
- **WHEN** the exact Dataoad or MCPHub revision or its dependency lockfile cannot be verified
- **THEN** the complete source inventory is marked incomplete and candidate promotion is blocked

#### Scenario: Dependency license or version is unreviewed
- **WHEN** any source-inventory package, including a benchmark-only MCPHub transitive package, has an unreviewed dependency license or unresolved version
- **THEN** the dependency review blocks the candidate and records the specific unresolved component without claiming a clean review

#### Scenario: Raw CI inventory is reviewed only at promotion
- **WHEN** release promotion selects a schema-valid source inventory retained by development CI and a separately reviewed license record
- **THEN** it applies the reviewed declarations to that exact inventory and verifies the complete package-set digest and evidence before any publish job can run

#### Scenario: License review belongs to an older inventory
- **WHEN** a source-inventory package has a review entry but the canonical package-set digest, package identity, declared license, or evidence reference no longer matches
- **THEN** candidate validation rejects that review until the changed inventory is reviewed again

### Requirement: Candidate provenance is bound to exact artifacts

CI SHALL attest candidate wheel and sdist build provenance and the artifact-specific shipped SBOM, and SHALL verify each attestation against the exact artifact digest and source commit before promotion. Ordinary build and test jobs SHALL NOT receive OIDC permission. A separate attestation job MAY receive only the permissions needed to attest and verify; it SHALL have no PyPI upload authority.

#### Scenario: Candidate attestation verifies
- **WHEN** a reviewer checks a candidate artifact and shipped SBOM
- **THEN** the recorded attestations verify against that artifact's digest and pinned source commit

#### Scenario: Artifact changes after attestation
- **WHEN** an artifact's digest differs from its recorded attestation
- **THEN** promotion fails and the altered artifact is not uploaded

#### Scenario: Ordinary test job asks for publishing identity
- **WHEN** CI inspects permissions for a build or test job
- **THEN** the job has no PyPI environment and no publishing OIDC permission

### Requirement: Trusted publication remains gated by reviewed evidence

The prepared PyPI workflow SHALL accept only protected, GitHub-verified signed annotated stable `vX.Y.Z` tags matching `pyproject.toml` whose tag object targets a tested commit on `master`. The publish job SHALL depend on successful candidate checks and declared release-gate flags, use a protected `pypi` environment requiring a reviewer, and use a verified PyPI trusted publisher bound to that workflow and environment. The reviewer SHALL verify underlying PRD §19 Gate C/E evidence; flags alone SHALL NOT establish a gate pass. This change SHALL NOT push a tag or upload to PyPI or TestPyPI.

#### Scenario: Protected tag and reviewed evidence permit a future release
- **WHEN** a matching protected stable tag points to a checked `master` commit and the reviewer confirms Gate C/E evidence against PRD §19
- **THEN** only the protected publish job may request PyPI OIDC identity for the verified candidate artifacts

#### Scenario: Flag is true without independently verified evidence
- **WHEN** CI sees declared Gate C/E pass flags but the reviewer cannot verify the required integrations or preferences
- **THEN** publication remains blocked and readiness does not report those gates as passed

#### Scenario: Tag does not match the candidate
- **WHEN** a tag is unprotected, prerelease, not on `master`, or differs from the candidate package version
- **THEN** the publish job does not upload any artifact

#### Scenario: Tag lacks a verified signature
- **WHEN** a release ref is a lightweight tag, its annotated object lacks a GitHub-verified valid signature, or that object targets a different commit
- **THEN** the candidate gate fails before any publish job can receive PyPI identity

#### Scenario: External trust is not configured
- **WHEN** the GitHub environment protection or PyPI pending publisher cannot be verified
- **THEN** the change remains incomplete and PRD §17 trusted publishing remains open

### Requirement: Optional dependency updates preserve adapter behavior

If a supported Python version cannot install or pass with the current bounded MCP or Pydantic optional dependency, this change MAY select a reviewed compatible release only after license, hook, transport, conformance, security, and fault probes pass with unchanged adapter source. If adapter source or execution semantics must change, the affected support claim SHALL remain blocked pending a separate approved change.

#### Scenario: New optional version passes existing adapter probes
- **WHEN** a reviewed bounded dependency update resolves on Python 3.15 and all existing adapter safety probes pass
- **THEN** the candidate may use that version after the full clean-install matrix passes

#### Scenario: New optional version changes a required hook
- **WHEN** compatibility requires an MCP or Pydantic adapter source change
- **THEN** this change stops that compatibility work and does not claim the affected version supported
