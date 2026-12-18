## Why

The project owner has decided that the interview and competitive comparison gates are unnecessary for this project. The [PRD](../../../../docs/PRD.md) and current delivery spec still make Gates A and B mandatory, so the authoritative documents must reflect that decision before further work proceeds.

## What Changes

- Retire Gates A and B as project validation requirements and remove their proceed/stop thresholds from PRD §19.
- Replace Gate B as the prerequisite for choosing the P0 framework adapter with a focused evaluation of candidate hook behavior when FR-015 implementation begins.
- Update current status and delivery requirements to report the remaining Gates C, D, and E accurately. Preserve prior validation records as historical evidence rather than claiming A or B passed.

The user-visible outcome is a plan with no interview or competitive-comparison gate blocking P0. This change does not implement FR-015, choose a framework now, relax execution safety, or mark the product customer-validated.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `walking-skeleton-delivery`: Gate reporting now covers the remaining applicable PRD gates and no longer requires A/B evidence.

## Impact

- **Requirements:** PRD §1.3, §14.2, §17–19, and FR-015/FR-007 planning. No FR-xxx behavior changes in this documentation-only revision.
- **Layers:** PRD, README, validation and verification documents, technical project context, AGENTS.md build-order note, and the OpenSpec delivery spec. No Rust core, bindings, Python API, adapter, integration, reference, dependency, wheel matrix, or journal change.
- **Invariants:** None of AGENTS.md §2's execution invariants are changed. Gate D's technical evidence and Gates C/E's independent integration and product-form evidence remain required.
- **Risk:** Removing A/B means the project will proceed without their incident or competitive evidence. Public claims must remain limited to demonstrated implementation and CI evidence.
- **ADR impact: none.** This is an owner-authorized product validation policy revision, not an architectural choice. It does not change state transitions, retry, durability, hashes, approvals, FFI, permits, MCP mapping, dependencies, supported wheels, version floors, or public APIs.
