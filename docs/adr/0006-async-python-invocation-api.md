# ADR-0006: Async Python invocation API

**Date**: 2026-12-17
**Status**: accepted
**Deciders**: Project owner

## Context

The walking skeleton runs one synchronous Python callable, while the planned Python package owns asyncio integration and later adds asynchronous callables. Journal operations can block and must not run on the event loop. A public invocation shape chosen now should remain usable as adapter capabilities grow.

## Decision

Use `async Runtime.invoke(...)` as the first public invocation API, including for the synchronous callable in the walking skeleton. Keep journal work off the event loop. Registration and authenticated `resolve()` remain host-controlled operations.

## Alternatives Considered

### Synchronous-only public invocation

- **Pros**: Simpler first callable path.
- **Cons**: A later async API would change the public invocation shape or require parallel semantics.
- **Why not**: The planned Python layer already owns asyncio integration.

### Duplicate sync and async public APIs in the first slice

- **Pros**: Flexibility for callers.
- **Cons**: More surface area and two paths to test before the core boundary is proven.
- **Why not**: The walking skeleton should stay small.

## Consequences

### Positive

- One public invocation shape can support later callable and MCP adapters.
- Disk-touching native calls can be scheduled away from the event loop.

### Negative

- The synchronous callable requires scheduling from an async invocation even in the first slice.

### Risks

- A caller timeout must not imply the worker or any remote effect stopped; the first slice must preserve an unknown outcome when the callable may continue.
