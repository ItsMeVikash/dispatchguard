# ADR-0003: Dispatch permit consumption

**Date**: 2026-12-17
**Status**: accepted
**Deciders**: Project owner

## Context

PRD FR-022 requires dispatch through an opaque, invocation-bound, single-use `DispatchPermit` issued only after durable `DISPATCHING`. The permit prevents an adapter from accidentally skipping core checks. A process can crash between journal commit and target invocation, so recovery must remain conservative.

## Decision

The core issues an opaque permit only after the durable `DISPATCHING` commit. The adapter presents it immediately before invoking the callable; the core consumes it once and requires that consumed, invocation-matched permit for finalization. A crash after the commit but before invocation still recovers conservatively as unknown.

## Alternatives Considered

### Consume only at finalization

- **Pros**: Simpler adapter start path.
- **Cons**: The same permit could be presented for more than one target invocation before finalization.
- **Why not**: It weakens the single-use dispatch boundary.

### Construct permit in Python

- **Pros**: Easier Python adapter integration.
- **Cons**: The adapter could mint a permit without a durable commit or trusted checks.
- **Why not**: Violates the core-issued permit requirement.

## Consequences

### Positive

- Each issued permit authorizes at most one adapter start.
- Finalization can verify the same invocation crossed the dispatch boundary.

### Negative

- A crash in the gap after journal commit and before invocation is still classified as unknown on recovery.

### Risks

- Permit state must be protected against reuse, cross-invocation use, and FFI object copying; tests must cover each case.
