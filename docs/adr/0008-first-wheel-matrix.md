# ADR-0008: First wheel matrix

**Date**: 2026-12-17
**Status**: accepted
**Deciders**: Project owner

## Context

PRD section 14.5 lists a candidate cross-platform wheel matrix to be finalized and requires clean-install and integration tests for every claimed platform. Gate D assesses whether the walking skeleton can be delivered reliably on those platforms. Building every candidate wheel before the first slice is proven would delay that assessment.

## Decision

Target Linux x86_64 (manylinux), macOS arm64, and Windows x86_64 for the walking skeleton. Claim support for each only after CI builds, clean installs, and passes FFI integration tests. Add Linux aarch64, musllinux, and macOS x86_64 as tested capacity allows; the PRD's broader matrix remains a candidate, not an existing support claim.

## Alternatives Considered

### Claim the full candidate matrix immediately

- **Pros**: Broad reach from the first release.
- **Cons**: Untested builds could be presented as supported and delay Gate D.
- **Why not**: Support claims require per-platform evidence.

### Build only on the local machine

- **Pros**: Fastest initial setup.
- **Cons**: Does not test the cross-platform wheel delivery risk.
- **Why not**: Gate D exists to validate that risk early.

## Consequences

### Positive

- The first matrix includes the three major desktop/server OS families.
- Platform claims stay tied to clean-install and FFI evidence.

### Negative

- Other PRD candidate platforms remain unclaimed until tested.

### Risks

- A target may fail CI; the project must withhold its support claim until the failure is fixed or narrow the matrix with an explicit Gate D report.
