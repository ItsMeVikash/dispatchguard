# ADR-0018: Atomic encrypted audit evidence and bounded delivery

**Date**: 2026-12-22
**Status**: accepted
**Deciders**: Project owner

## Context

FR-011 requires structured redacted audit events and defined delivery semantics. The runtime currently constructs events in memory. Process death must not leave an effectful permit without its pre-dispatch audit evidence, and a failed post-dispatch sink must not change outcome certainty.

## Decision

Rust constructs a versioned redacted event with PRD §5.6 fields, including keyed `arguments_hmac`, hashes, policy version, evidence, retry, protocol version, and key ID. It excludes raw arguments, results, credentials, auth headers, approval tokens, and exception text. The v1 record uses XChaCha20-Poly1305 with a fresh 24-byte random nonce per event. The 256-bit key is `HMAC-SHA256(K_root, ASCII("dispatchguard:audit-encryption-key:v1"))`, separate from approval and argument keys. Associated data is RFC 8785 UTF-8 JSON of exactly `{"version":1,"tenant_id":...,"event_id":...,"key_id":...}`; SQLite stores this header, nonce, and ciphertext plus tag as separate binary columns. The implementation must pass Rust 1.100, dependency, and license checks. Startup requires the same key ID while events remain pending; rotation needs a separate migration.

For an effectful dispatch, one SQLite transaction inserts the encrypted pre-dispatch event and `DISPATCHING` attempt row, then Rust issues the permit. Storage full, lock failure, encryption failure, or spool-capacity exhaustion before commit yields no permit and no target call. Read-only dispatch is best-effort and reports local audit health failure. Final events use the bounded local spool; post-dispatch sink/spool failure preserves execution state and raises a health signal. A trusted host drain API reads decrypted redacted events and acknowledges by event ID after sink delivery. Delivery is at-least-once; consumers deduplicate by event ID. The spool is per-runtime and durable in SQLite.

## Alternatives Considered

### Sink call before dispatch without local persistence
- **Pros**: No local spool.
- **Cons**: No atomic audit/dispatch boundary.
- **Why not**: Required local evidence could be lost at process death.

### Treat post-dispatch audit failure as tool failure
- **Pros**: Simple propagation.
- **Cons**: Misstates execution certainty.
- **Why not**: Audit availability is independent of tool outcome.

## Consequences

### Positive
- Effectful permits have atomic durable audit evidence.
- Delivery failure stays observable without changing execution state.

### Negative
- Encryption and SQLite add effectful-path latency.
- The host must drain and acknowledge; a local spool is not a remote delivery guarantee.

### Risks
- Nonce reuse or wrong key ID threatens confidentiality or availability; use vetted primitives and restart tests.
- Spool exhaustion blocks new effectful dispatches until drained.
