# ADR-0007: Python and Rust version policy

**Date**: 2026-12-17
**Status**: accepted
**Deciders**: Project owner

## Context

The official MCP Python SDK currently requires Python 3.11 or newer. PRD section 14.5 requires `abi3` wheels at the SDK-determined Python minimum and a documented Rust MSRV. Dependency versions must be chosen from current metadata rather than memory. The local Python 3.9.6 is below the planned package minimum.

## Decision

Set Python 3.11 as the package minimum and build the native extension with `abi3` at that floor. Set and document the Rust MSRV only after checking the chosen dependencies' requirements. Keep dependency versions in `Cargo.lock` and verify compatible licenses.

## Alternatives Considered

### Python 3.9 minimum

- **Pros**: Matches the Python version initially observed locally.
- **Cons**: Below the official MCP SDK's current minimum.
- **Why not**: The planned MCP adapter must use that SDK.

### Pick a Rust MSRV before dependency selection

- **Pros**: Immediate published number.
- **Cons**: Could be incompatible with required crates or unnecessarily restrictive.
- **Why not**: The PRD requires a verified, documented policy rather than an arbitrary value.

## Consequences

### Positive

- The Python ABI floor aligns with the official SDK's stated requirement.
- The Rust MSRV will have a documented compatibility basis.

### Negative

- Local Python 3.9.6 cannot be used to develop or test the planned package.

### Risks

- SDK metadata may change; recheck the exact selected release before implementation and document any required revision.

## Sources checked

- Official SDK package metadata: https://github.com/modelcontextprotocol/python-sdk/blob/main/pyproject.toml
- Official SDK installation guide: https://github.com/modelcontextprotocol/python-sdk/blob/main/docs/get-started/installation.md
