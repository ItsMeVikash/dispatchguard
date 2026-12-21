# ADR-0012: Versioned single-use approval binding and journal transaction

**Date**: 2026-12-21
**Status**: accepted
**Deciders**: Project owner

## Context

FR-005 and PRD §5.3 require approval to bind the exact invocation, principal, agent, tenant, arguments, three contract hashes, policy version, approver, issuance/expiry, and nonce. The runtime has a zeroized HMAC root key and durable SQLite dispatch journal but no approval states or nonce ledger. An approval must not permit a changed request, cross-tenant use, replay, or dispatch before the journal is durable. Pending approvals must not survive restart in v0.1.

## Decision

Rust keeps pending approvals in memory as bound IDs, trusted context, hashes, policy version, expiry, and nonce; it stores no raw arguments there. The `AWAITING_APPROVAL` result exposes a frozen redacted request with those bindings and no token or raw arguments. The host authenticates a human approver; `issue_approval(invocation_id, approver_id)` checks a trusted per-tool, tenant-scoped approver rule and has Rust sign the pending request. The root key stays in zeroized Rust memory.

The v1 token wire form is `DGAP1.<payload>.<tag>`, with unpadded base64url components. `payload` decodes to strict RFC 8785 canonical UTF-8 JSON with exactly these fields: `invocation_id`, `tool_id`, `principal_id`, `agent_id`, `tenant_id`, `arguments_hash`, `server_structural_hash`, `server_semantic_hash`, `local_contract_hash`, `policy_version`, `approver_id`, `issued_at`, `expires_at`, and `nonce`. Timestamps are integer Unix seconds, hashes are lowercase 64-character hex, and nonce is lowercase hex of 16 or more cryptographically random bytes. The tag is `HMAC-SHA256(K_approval, ASCII("dispatchguard:approval-token:v1") || 0x00 || payload_bytes)`. `K_approval = HMAC-SHA256(K_root, ASCII("dispatchguard:approval-token-key:v1"))`. The `arguments_hash` field is lowercase hex of `HMAC-SHA256(K_arguments, JCS(validated_arguments))`, where `K_arguments = HMAC-SHA256(K_root, ASCII("dispatchguard:approval-arguments-key:v1"))`. The version marker and MAC domain are fixed; parsers reject noncanonical JSON, duplicate/extra/missing fields, noncanonical base64url, malformed values, and oversized tokens. Tag comparison is constant time.

`resume()` requires the host to resubmit the original arguments and trusted context. Rust validates arguments, recomputes their canonical HMAC, reruns current policy, rechecks the guard, and verifies every token binding against the in-memory pending request, the current contract hashes, and a stable policy version. A token is required even if the current policy returns `ALLOW`; `DENY` terminates the pending request. Expiry produces `APPROVAL_EXPIRED`; other invalid token cases produce redacted `DENIED`/`INVALID_APPROVAL`, with no permit or target call. Only after all checks pass does one SQLite transaction repeat the guard check, insert the nonce into a unique-use ledger, and durably insert `DISPATCHING`. Transaction failure rolls back both writes and issues no permit. On success, the core removes pending state and issues the existing single-use `DispatchPermit`.

The core adds `VALIDATED → AWAITING_APPROVAL`, `AWAITING_APPROVAL → APPROVAL_EXPIRED` or `DENIED`, and `AWAITING_APPROVAL → DISPATCHING` only via the approved journal path to ADR-0002's legal transition table. A process restart clears pending approvals; an old token cannot resume without its pending request. A crash after durable `DISPATCHING` remains unknown under ADR-0001 and the unresolved-action guard. Approval wait time is excluded from the later FR-008 execution deadline.

## Alternatives Considered

### Persist pending approvals

- **Pros**: Approval prompts could resume across restart.
- **Cons**: Conflicts with the v0.1 PRD lifecycle and expands sensitive recovery state.
- **Why not**: The owner selected in-memory pending requests.

### Host signs tokens using a shared raw key

- **Pros**: The host could create tokens without a runtime call.
- **Cons**: Exposes or duplicates native key material and weakens the binding checks.
- **Why not**: AGENTS.md requires keys to stay in Rust memory; the owner selected Rust signing after host authentication.

### Record nonce separately from dispatch

- **Pros**: Simpler journal API.
- **Cons**: A crash window could consume approval without dispatch or dispatch without consuming approval.
- **Why not**: Atomic nonce use and dispatch preserves single use and journal-before-dispatch together.

## Consequences

### Positive

- Token replay and changed identity, arguments, contract, policy, or tenant fail before dispatch.
- Nonce use and durable dispatch share one transaction and one clear recovery boundary.
- No raw arguments, token, or credentials are written to audit or journal.

### Negative

- Approvals are lost on restart and must be requested again.
- The journal schema gains a nonce ledger and needs a versioned migration from existing databases.
- Key rotation invalidates pending tokens; existing journal key-ID startup rules still apply.

### Risks

- Concurrent resume attempts require one pending-state claim and a unique nonce constraint; tests must prove only one permit is issued.
- Wall-clock changes can affect expiry; the design must reject tokens with invalid issuance/expiry ordering and document clock assumptions.
