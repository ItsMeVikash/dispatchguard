# ADR-0005: FFI errors, panics, and GIL handling

**Date**: 2026-12-17
**Status**: accepted
**Deciders**: Project owner

## Context

PRD FR-022 requires a thin PyO3 boundary with typed errors, panic containment, GIL release for blocking work, and no event-loop stall from journal operations. Python must not duplicate core execution semantics, and sensitive values must not enter error text.

## Decision

Define stable error codes in Rust and map them to typed Python exceptions without raw arguments or results. Catch panics at every PyO3 entry point: fail closed before durable `DISPATCHING`, and preserve an unknown effectful outcome afterward. Release the GIL for journal I/O and run disk-touching calls off an asyncio event loop.

## Alternatives Considered

### String-only errors

- **Pros**: Smaller binding surface.
- **Cons**: Unstable handling and greater risk of leaking untrusted content.
- **Why not**: The PRD requires stable typed errors.

### Hold the GIL or run journal commits on the event loop

- **Pros**: Simpler scheduling.
- **Cons**: Blocking persistence stalls Python concurrency.
- **Why not**: Violates PRD section 14.5 and AGENTS.md section 6.

## Consequences

### Positive

- Python callers can handle stable errors without parsing messages.
- Panics and durable I/O do not escape or stall the host event loop.

### Negative

- Every native entry point requires explicit panic and error mapping tests.

### Risks

- Panic timing around `DISPATCHING` is security-sensitive; inject panics on both sides of the durable boundary and verify the host survives.
