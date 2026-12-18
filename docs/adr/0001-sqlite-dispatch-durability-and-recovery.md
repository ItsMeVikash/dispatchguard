# ADR-0001: SQLite dispatch durability and recovery

**Date**: 2026-12-17
**Status**: accepted
**Deciders**: Project owner

## Context

An effectful tool may act even if the process loses its response or crashes before finalization. PRD FR-006 and FR-013 require durable `DISPATCHING` before dispatch and conservative recovery. FR-007 and FR-014 require an unresolved-action block when the outcome may have taken effect. The walking skeleton uses a local SQLite journal.

## Decision

Commit `DISPATCHING` durably before issuing a `DispatchPermit`; if that commit fails, do not dispatch. Commit an observed final state and its required unresolved-action record together. If finalization cannot be committed, return an unknown outcome for an effectful call. On restart, convert unfinished `DISPATCHING` records to unknown and create missing guard records in one recovery transaction. SQLite is the local journal and does not provide multi-replica deduplication.

Use a versioned local schema with separate invocation and unresolved-action records. Store state, trusted IDs, evidence, retry decision, timestamps, and keyed HMACs needed for correlation and guard lookup; store no raw arguments, results, credentials, or scope keys. Use SQLite WAL with `synchronous=FULL` for effectful dispatch, and fail closed if the required commit cannot complete.

The host supplies a persistent HMAC key and key ID. Rust keeps and zeroizes the key. Journal startup fails closed if existing records require a different key ID. Key rotation requires a later explicit migration; it must not silently make an unresolved-action record invisible.

For the Python binding, the host supplies a path to a protected key file. Rust reads the file directly into Rust-owned memory that is zeroized on drop; key bytes do not cross the Python FFI. File provisioning and access control belong to the host. The runtime does not log the path or key contents.

## Alternatives Considered

### Separate or best-effort state and guard writes

- **Pros**: Fewer transaction constraints and possibly lower write latency.
- **Cons**: A confirmed-looking result could be stored or returned without the replay block it requires.
- **Why not**: It weakens conservative recovery and unsafe-replay protection.

### In-memory dispatch tracking

- **Pros**: Simpler and faster on the local path.
- **Cons**: A process crash can erase evidence that the call may have reached the target.
- **Why not**: It cannot satisfy FR-013.

## Consequences

### Positive

- The journal records dispatch intent before the target may act.
- Recovery preserves uncertainty and its replay block after a crash.

### Negative

- Effectful dispatch pays for a durable commit.
- The local journal does not coordinate multiple replicas.

### Risks

- Journal write failure must fail closed before dispatch and preserve uncertainty after dispatch; deterministic fault tests must cover both paths.
