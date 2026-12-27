# ADR-0016: Core-authorized MCP retry and idempotency

**Date**: 2026-12-22
**Status**: accepted
**Deciders**: Project owner

## Context

FR-007 and PRD §§8–9 require a transport retry matrix and provider-enforced same-key idempotency. An MCP adapter must not decide a network exception is safe to replay or let a model retry bypass the unresolved-action guard.

## Decision

Trusted `HostContext` gains optional `intent_id` and `session_id`. Rust derives the key from the host root key, tenant, principal, tool ID, and intent ID; without intent ID, it uses the PRD fallback hash of session ID, tool ID, and canonical arguments. The model cannot set these fields. A same-key/different-arguments conflict is a local pre-dispatch error. MCP defaults to no provider guarantee.

After each attempt the adapter reports typed evidence. Rust exclusively decides retry using evidence, effect, failure semantics, retry policy, provider guarantee, exact key, and remaining window. A default of one automatic retry has a finite host cap and original absolute deadline; Python schedules jittered backoff and injects the same Rust-generated key by the declared HEADER, META, or ARGUMENT mode. Rust authorizes each attempt. Ambiguous effectful attempts without provider-enforced same-key protection deny retry and create an unresolved action. The guard blocks new invocations; only a core-bound retry of that same invocation may bypass its own guard. A final ambiguous outcome remains unknown and guarded.

Each attempt has a durable dispatch record or attempt row and a single-use permit. Its pre-dispatch audit event and row commit before the first byte. Recovery of unfinished attempts is unknown and never schedules an automatic retry on restart.

## Alternatives Considered

### Python adapter retries SDK errors
- **Pros**: Uses familiar SDK helpers.
- **Cons**: Bypasses core evidence and guard authority.
- **Why not**: Retry semantics live in Rust.

### Block every retry after ambiguity
- **Pros**: Simpler guard.
- **Cons**: Omits provider-enforced same-key behavior.
- **Why not**: The owner approved the same-invocation exception.

## Consequences

### Positive
- Model replay stays blocked while an eligible transport retry can finish one bound invocation.
- The same key and deadline constrain attempts.

### Negative
- Provider enforcement is a trusted developer assertion, not something this runtime proves.
- Journal schema gains attempt identity.

### Risks
- Crash recovery cannot infer retry safety; unfinished attempts recover to unknown.
- Argument or window mismatches must fail before another permit.
