# ADR-0016: Core-authorized MCP retry and idempotency

**Date**: 2026-12-22
**Status**: proposed
**Deciders**: Project owner

## Context

FR-007 and PRD §§8–9 require a transport retry matrix and provider-enforced same-key idempotency. The current core returns `DENY_RETRY` for ambiguous effectful callable results. An MCP adapter must not decide that a network exception is safe to replay or let a model retry bypass the unresolved-action guard.

## Decision

Trusted `HostContext` gains optional `intent_id` and `session_id`. Rust derives the key from the host root key, tenant, principal, tool ID, and intent ID; without intent ID, it uses the PRD's hash of session ID, tool ID, and canonical arguments as the fallback intent. The model never supplies these fields. A same-key/different-canonical-arguments conflict is a local pre-dispatch error. The idempotency mode and positive provider window are already typed contract fields; an MCP tool defaults to no provider guarantee.

The adapter reports typed evidence after each attempt. Rust exclusively computes the next retry decision using evidence, effect, failure semantics, retry policy, provider guarantee, key identity, and remaining provider window. A default of one automatic retry is bounded by a host-configurable finite cap and the original absolute deadline; Python schedules jittered backoff and injects the identical Rust-generated key by the declared HEADER, META, or ARGUMENT mode. Rust authorizes each attempt. A failed pre-byte attempt may retry only if the declared policy allows. Ambiguous effectful attempts without a provider-enforced same-key guarantee deny retry and create an unresolved action. The guard blocks new invocations; only a core-bound retry of that same invocation may bypass its own guard under the guarantee. A definitive result closes the attempt sequence, while a final ambiguous outcome remains unknown and guarded.

Each attempt has its own durable dispatch record or attempt row, written with the pre-dispatch audit event before that attempt's first byte. A permit is single-use per attempt. Recovery of an unfinished attempt is unknown; it never silently schedules a retry on restart. The schema migration and attempt ownership are versioned and tested before adapter work.

## Alternatives Considered

### Let the Python adapter retry SDK errors
- **Pros**: Direct integration with common SDK retry helpers.
- **Cons**: Bypasses the core evidence and guard policy.
- **Why not**: All retry authority is a Rust-core invariant.

### Block every same-key retry after an ambiguous attempt
- **Pros**: Simpler guard implementation.
- **Cons**: Omits the PRD's provider-enforced same-key retry path.
- **Why not**: The owner approved the same-invocation exception with exact key, arguments, and window checks.

## Consequences

### Positive
- Model-level replay remains blocked while an eligible transport retry can complete inside one bound invocation.
- The same key and original deadline constrain every automatic attempt.

### Negative
- Provider enforcement is a trusted developer assertion, not something this runtime can prove.
- The journal gains attempt identity and migration/recovery rules.

### Risks
- A crashed process cannot infer a safe retry; startup converts unfinished attempts to unknown and keeps the guard.
- Any mismatch in canonical arguments or provider window must fail closed before another permit.
