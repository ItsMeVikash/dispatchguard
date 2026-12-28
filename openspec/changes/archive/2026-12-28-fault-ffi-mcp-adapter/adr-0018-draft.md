# ADR-0018: Atomic encrypted audit evidence and bounded delivery

**Date**: 2026-12-22
**Status**: proposed
**Deciders**: Project owner

## Context

FR-011 and PRD §§5.6 and 13 require structured redacted audit events and defined failure semantics. The current runtime constructs in-memory events but does not deliver them durably. A process kill must not leave an effectful dispatch permit without its required pre-dispatch audit evidence; a failed post-dispatch sink must not change a known tool outcome.

## Decision

Rust constructs a versioned redacted event with the PRD §5.6 fields, including keyed `arguments_hmac`, contract hashes, policy version, evidence, retry decision, protocol version, and key ID. It never includes raw arguments, results, credentials, auth headers, approval tokens, or exception text. The v1 record uses XChaCha20-Poly1305 with a fresh 24-byte random nonce per event. The 256-bit key is `HMAC-SHA256(K_root, ASCII("dispatchguard:audit-encryption-key:v1"))`, distinct from approval and argument keys. Associated data is the RFC 8785 UTF-8 JSON of exactly `{"version":1,"tenant_id":...,"event_id":...,"key_id":...}`; the database stores that header, nonce, and ciphertext plus tag as separate binary columns. A RustCrypto implementation must pass Rust 1.100, transitive-license, and dependency checks before use. Startup requires the same key ID for pending events; rotation needs a separate migration.

For an effectful dispatch, one SQLite transaction inserts the encrypted pre-dispatch event and `DISPATCHING` attempt row, then the core issues the permit. Storage full, lock failure, encryption failure, or spool-capacity exhaustion before that commit yields no permit and no target call. Read-only dispatch remains best-effort but records local audit health failure. Final events use the same bounded local spool; a failed sink or spool write after dispatch preserves the execution state and raises a local health signal. A trusted host drain API reads decrypted redacted events and acknowledges by event ID only after successful sink delivery. Repeated drain is at-least-once; consumers deduplicate by event ID. The spool is per runtime, size-capped, and durable in the existing single-writer SQLite database.

## Alternatives Considered

### Sink call before dispatch without local persistence
- **Pros**: No local encrypted spool.
- **Cons**: Process death between sink return and dispatch has no atomic local evidence boundary.
- **Why not**: Durable audit and journal must commit together.

### Treat post-dispatch audit failure as tool failure
- **Pros**: Simple error propagation.
- **Cons**: Misstates a known or unknown execution outcome.
- **Why not**: Outcome certainty is independent of sink availability.

## Consequences

### Positive
- Effectful permits have atomic durable audit evidence.
- Delivery failure is observable without changing execution certainty.

### Negative
- Additional SQLite writes and encryption increase effectful-path latency.
- The host must drain and acknowledge events; a local spool is not a remote delivery guarantee.

### Risks
- Nonce reuse or key-ID mismatch could compromise confidentiality or availability; use vetted primitives, atomic nonce management, and restart tests.
- Spool exhaustion fails closed for new effectful dispatches and requires an operator health signal.
