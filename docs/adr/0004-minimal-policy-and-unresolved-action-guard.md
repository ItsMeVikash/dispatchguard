# ADR-0004: Minimal policy and unresolved-action guard

**Date**: 2026-12-17
**Status**: accepted
**Deciders**: Project owner

## Context

The walking skeleton must dispatch one Python callable without weakening PRD FR-005, FR-007, or FR-014. The full policy, approval, and guard features are later milestones. Trusted effect classification and a guard key are required now to make an unknown outcome safe from automatic replay.

## Decision

The host registers the tool's effect class, failure semantics, and scope-key function. The core treats an omitted effect class as effectful, denies dispatch if trusted policy cannot be evaluated, and blocks an unresolved `(tenant, tool, scope)` key. Only an authenticated host actor may call `resolve()`; model-supplied identity has no authority.

After Rust validates arguments, the Python API calls the host-registered `scope_key_fn` and passes its result to the core. The core computes the keyed HMAC, checks the `(tenant, tool, scope)` guard, and stores no raw scope key. Invocation arguments cannot supply or override the registered function.

The host supplies a persistent HMAC key and key ID. Rust keeps and zeroizes the key. If the journal contains records associated with a different key ID, startup fails closed until an explicit key migration is designed.

The Python binding accepts a host-managed protected key-file path, not Python key bytes. Rust reads the key and zeroizes it on drop, including startup failure paths.

## Alternatives Considered

### Trust model arguments or MCP annotations

- **Pros**: Less host configuration.
- **Cons**: Untrusted data could expand authorization or misclassify effects.
- **Why not**: Violates the trusted-source requirement.

### Defer the guard and resolution path

- **Pros**: Smaller initial slice.
- **Cons**: An ambiguous effectful call could be replayed, or its scope could remain blocked without recovery.
- **Why not**: The first executable slice must preserve the replay invariant.

## Consequences

### Positive

- Reworded arguments do not bypass the unresolved-action block.
- Policy failure and unknown effect class have conservative behavior.

### Negative

- The host must define a stable scope key and supply authenticated actor context for resolution.

### Risks

- A scope key that is too narrow may miss a replay; one that is too broad may block unrelated work. Test both tenant isolation and reworded calls.
