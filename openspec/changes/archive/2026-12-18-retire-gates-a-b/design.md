## Context

The [owner-approved proposal](proposal.md) revises product validation policy in PRD §19. Gates A and B were previously mandatory and Gate B also delayed the FR-015 framework choice. The implementation and wheel evidence do not depend on those product experiments. [ADR-0008](../../../../docs/adr/0008-first-wheel-matrix.md) and Gate D still govern tested platform claims; no accepted ADR depends on A or B.

## Goals / Non-Goals

**Goals:** Make current authoritative sources agree that A/B are retired; keep C/D/E thresholds; select the framework adapter only after checking candidate hooks during that future task; preserve historical evidence without presenting A/B as passed.

**Non-Goals:** Implement or pick the framework adapter, change P0 FR IDs, alter execution semantics, or claim customer validation.

## Decisions

1. **Record retirement, not a pass.** PRD §19 drops A/B thresholds, while the validation record notes the owner's 2026-12-18 decision and that no A/B evidence was collected. Reclassifying them as passed would misstate the evidence.
2. **Move the framework choice to implementation planning.** FR-015 remains P0. Before choosing between candidates, verify that its tool-call hooks can route calls through the runtime and carry unknown outcomes without implicit retry. A full six-requirement competitive exercise is no longer required.
3. **Keep historical OpenSpec artifacts immutable.** The archived walking-skeleton proposal and design describe the decision at that time. Update the current main delivery spec with a MODIFIED requirement, and leave the archived record as history.
4. **No runtime boundary changes.** Core, PyO3, Python APIs, adapters, disk I/O, GIL handling, typed errors, and pre/post-DISPATCHING panic behavior are untouched. No C4 diagram or new ADR is needed for this documentation policy revision.

## Risks / Trade-offs

- **Less incident and competitor evidence** → Keep claims tied to actual CI and integration results; Gate C still tests independent adoption.
- **Framework choice lacks a full market comparison** → Require an explicit hook check in the FR-015 design before implementation.
- **Stale references misrepresent gate status** → Search current PRD, README, AGENTS.md, technical context, verification, validation, and main spec; retain archived documents as historical only.

## Migration Plan

Update the PRD first, then current derived documents and the main OpenSpec spec. No data or code migration. A later product decision can add new validation experiments through another PRD revision.

## Open Questions

The framework candidate is deliberately unresolved until FR-015 planning; it is not a blocker for the present build step.
