## Context

The implemented callable path has bounded admission, deadlines, policy/approval preflight and final checks, core-issued permits, SQLite `DISPATCHING`, unresolved-action guard, output withholding, and panic containment. It lacks the full PRD §15.1 fault/FFI campaign. There is no MCP adapter, durable drift pin, core MCP retry path, or durable audit delivery. This change follows the [approved proposal](proposal.md) and every [locked decision](grill-qa.md). The PRD remains the product source; this design covers FR-003/007/011/013/016/022 and regression of FR-001/002/004/005/006/008/009/010/012/014.

The cross-boundary views are [system context](../../../docs/architecture/c4-context-mcp-audit.md) and [containers](../../../docs/architecture/c4-containers-mcp-audit.md). The accepted choices are [ADR-0015](../../../docs/adr/0015-trusted-official-sdk-mcp-transport.md), [ADR-0016](../../../docs/adr/0016-core-authorized-mcp-retry-idempotency.md), [ADR-0017](../../../docs/adr/0017-durable-tenant-scoped-mcp-contract-review.md), and [ADR-0018](../../../docs/adr/0018-atomic-encrypted-audit-delivery.md). Existing ADR-0001/0002/0003/0005/0009/0011/0012/0013/0014 remain controlling for durability, state, permits, FFI, hashes, policy, approvals, admission, and output.

## Goals / Non-Goals

**Goals:**
- Complete callable/core Step 5 evidence before Step 6 MCP implementation, without weakening existing tests.
- Execute discovered tools through the official SDK only after the core's final policy, guard, drift, audit, journal, and permit checks.
- Classify transport outcomes from evidence, keep unknown unknown, and implement only core-authorized bounded retry.
- Persist reviewed tenant/tool contract pins and encrypted redacted audit events with restart-safe semantics.
- Publish a modern and legacy MCP evidence table, reproducible fault campaigns, and limitations.

**Non-Goals:**
- Stdio, shell installation, a custom MCP client, MRTR continuation, Tasks reconciliation, fixed HTTP API, a framework adapter, shared journals, and remote audit delivery guarantees.
- Exactly-once execution, remote rollback on cancellation, provider idempotency verification, or elimination of the check-to-call definition race.

## Decisions

### 1. Ordered build and evidence gate

Step 5 begins with deterministic failpoint coverage at each SQLite transition and approval/audit journal boundary, kill-and-restart cases, FFI panic cases, many-thread/loop stress, and 10× measured overload. The 10,000-case panic/fuzz and kill-step campaign is a dedicated required gate before archive; every wheel runs a shorter smoke suite. Minimal defects found by these tests are fixed before Step 6 begins. This preserves AGENTS.md §12's order inside one large proposal.

### 2. Trusted MCP authority and official SDK

`Runtime.register_mcp_server` receives trusted server ID, tenant scope, HTTPS origin/endpoint allowlist, credential provider, explicit proxy policy, protocol fallback policy, header/path allowlist, drift settings, and retry settings. Server discovery produces `ToolContract` candidates with stable `<server-id>/<tool-name>` IDs and `source_type=MCP`. The trusted target identifier is in the local hash; URLs and secrets are not exposed to the model. Core registration validates schemas and hashes as for callable tools. MCP annotations remain untrusted hints; effect defaults to UNKNOWN and is effectful until host classification. Collisions fail.

Use the SDK's public client/transport customization hooks, with its HTTP client configured for no implicit environment proxies and no redirects. A response hook or equivalent supported SDK extension must reject even same-origin redirects before another request is sent; test this for discovery, credentials, and `tools/call`. Verify the configured HTTPS origin on every connection; loopback HTTP exists only in tests. A discovered `x-mcp-header` declaration must match an exact trusted parameter-path/header allowlist and the spec's validity constraints; otherwise discovery fails closed. The current FR-004 profile rejects unknown keywords, so the MCP-only schema profile admits precisely vetted `x-mcp-header` at statically reachable primitive properties; callable schemas and all other unknown keywords keep the existing rejection rule. The SDK performs required [MCP header encoding](https://modelcontextprotocol.org/specification/2026-07-28/basic/transports/streamable-http), while DispatchGuard never logs values.

The SDK probes modern `server/discover` and negotiates the version. A legacy server may fall back by trusted policy (ALLOW with warning by default, DENY in strict mode). The negotiated protocol version is included in every MCP audit event. No elicitation or sampling capability is advertised. The official SDK version range is lower- and upper-bounded; the minimum and latest supported releases run CI. The exact minimum is selected only after testing its public hook behavior, Python compatibility, MSRV-independent license policy, and modern/legacy results. If no supported hook can guarantee permit-before-first-byte or streaming caps, Step 6 pauses for explicit architecture review.

### 3. Evidence and result certainty

The binding accepts an enum of typed observed evidence plus a bounded, redacted metadata tuple; it never parses arbitrary exception messages into certainty. Rust maps it to state, retry decision, and guard behavior. The adapter's normative evidence table is:

| Observed event | State / evidence | Retry boundary |
| --- | --- | --- |
| Proven DNS, connect, or TLS failure before request bytes | `FAILED_PRE_DISPATCH / PROVEN_LOCAL` | Only if trusted retry policy permits |
| Request may have been written, then reset/timeout/stream cut; SDK cannot prove no write | `UNKNOWN_AFTER_DISPATCH` | Effectful: same-invocation provider-enforced path only |
| Intermediary 5xx, including 502/504 | `UNKNOWN_AFTER_DISPATCH` | Same conservative rule |
| Verified pre-processing protocol rejection: HTTP 401/403, [`HeaderMismatch -32020`](https://modelcontextprotocol.org/specification/2026-07-28/basic/transports/streamable-http), or [method not found `-32601`](https://modelcontextprotocol.org/specification/2026-07-28/basic/transports/streamable-http) | `FAILED_PRE_DISPATCH / SERVER_REJECTED` | Only transient cause and configured policy |
| MCP tool result `isError=true` | `FAILED_REPORTED` | Failure semantics and policy govern; never proven no-effect |
| Complete valid structured or text result | `SUCCEEDED` | No retry |
| Unexpected input-required result | `FAILED_REPORTED / UNSUPPORTED_INPUT_REQUEST` | No continuation in v1 |
| Unlisted code, malformed error, or insufficient evidence | `UNKNOWN_AFTER_DISPATCH` after possible write | Conservative guard |

The table is checked against the [2026-07-28 transport specification](https://modelcontextprotocol.org/specification/2026-07-28/basic/transports/streamable-http) and exercised for modern and legacy. Per the spec, `x-mcp-header` may mirror arguments into HTTP headers; trusted allowlisting and leak tests apply. Python and FFI do not decide a state from exception class alone. HTTP 401/403 are only `SERVER_REJECTED` with proof of pre-processing rejection; otherwise unknown. A provider error payload or `isError` never becomes `FAILED_PRE_DISPATCH`.

### 4. Attempt-aware dispatch and retry

Rust derives a purpose-separated idempotency key from trusted tenant, principal, tool, and host intent. Without intent ID, a documented session/tool/JCS-arguments fallback is used. A key/arguments mismatch fails before dispatch. One automatic retry is the default upper allowance; a host cap, absolute deadline, provider window, and typed contract policy can only narrow it. Rust authorizes each attempt; Python only schedules jittered backoff and transports the same key through the declared HEADER, META, or ARGUMENT mode. No provider guarantee is assumed from annotations.

The journal migration adds attempt identity under an invocation. A fresh single-use permit follows each attempt's atomic audit+`DISPATCHING` commit. A same-invocation retry may bypass only its own unresolved guard if the core proves identical arguments/key, active provider window, and authorization. New invocations, including model replay, remain guard-blocked until definitive outcome or authenticated resolution. Restart of an unfinished attempt yields unknown and never auto-retries. This is ADR-0016's explicit exception to the ordinary default `DENY_RETRY` for ambiguous effectful results.

### 5. Durable drift review

SQLite pins exact server structural, semantic, and local hashes by tenant/tool with append-only review history. Discovery/refresh computes candidates from trusted classification plus untrusted server fields, and compares with the pin. Structural drift defaults REJECT; semantic drift defaults REQUIRE_REVIEW; semantic ACCEPT_WITH_AUDIT is limited to read-only or explicit development profile. Local edits are audited developer-owned version changes. `diff` returns categories and hashes, without raw secrets; `review` authenticates a tenant/tool reviewer and compare-and-swaps the exact observed hash triple plus audit in one transaction. A subsequent observation invalidates a stale review.

Refresh occurs at registration, negotiated cache expiry, and per DESTRUCTIVE call when configured. The final core check reads the current pin immediately before the dispatch transaction. The protocol does not bind a tool definition hash to `tools/call`, so a server swap after that check remains possible and is documented.

### 6. Encrypted audit and delivery

Rust constructs only redacted PRD §5.6 fields. A purpose-derived key encrypts v1 events using XChaCha20-Poly1305, fresh random 24-byte nonces, and JCS associated data for version/tenant/event/key ID. An effectful pre-dispatch event and its `DISPATCHING` attempt row commit atomically in SQLite. Disk, encryption, key-ID, or spool-limit failure yields no permit. Read-only calls may proceed best-effort with local health failure. Final events enter the bounded durable spool; sink failure after dispatch preserves the execution result. Host drain/ack is trusted and at-least-once by event ID. Key rotation is a later migration, and restart needs the same key ID.

The size cap and default drain batch are measured using realistic event sizes and documented before implementation is complete. The cap applies to pending encrypted bytes, includes overhead, and is checked transactionally. No raw argument, result, token, credential, or exception text enters the event, spool, journal, logs, or model-safe error.

### 7. FFI, asyncio, and failure behavior

The Python adapter owns SDK transport, bounded off-loop credential-provider jobs, asyncio deadline and admission, and two finite output caps. The wire-response cap bounds bytes read from the SDK stream; if reached before a definitive complete result, the outcome is unknown with output withheld. The model-output cap bounds normalized JSON returned to the model; a complete definitive result can stay `SUCCEEDED` while its oversized value is withheld. A credential-provider timeout, exception, or saturation yields a redacted pre-dispatch result with zero tool-call bytes. The binding translates trusted config and typed evidence only, releases the GIL for hashing, validation, encryption, and disk I/O, and maps typed core errors to stable Python errors/results. Every disk-touching native call runs off the event loop. Core panics are contained before and after `DISPATCHING`; post-dispatch panic produces unknown with guard, never process abort. Cancellation after possible write never claims remote rollback.

## Risks / Trade-offs

- **SDK lacks a public permit or streaming hook** → Verify in a minimal official-SDK integration before adapter build; pause the affected Step 6 design if unavailable.
- **Redirect or credential forwarding via SDK internals** → Test every supported SDK release against cross-origin and same-origin redirects with canary credentials; require no-follow behavior before use.
- **Audit spool fills** → Fail closed for new effectful permits, report local health, and enable trusted drain/ack.
- **Drift check-to-call race** → Per-call destructive refresh and short cache lifetime reduce, but do not remove, the window.
- **Provider guarantee is false** → Treat it as explicit developer assertion and document the resulting risk.
- **Large combined scope** → Enforce Step 5 green before Step 6, separate migration and security test gates, and keep the ordinary wheel matrix fast.

## Migration Plan

The journal schema migration is versioned and transactional. Existing invocation, approval nonce, and guard rows retain their meaning. New audit and attempt tables initialize without backfilling historical in-memory events, which were never durable. Existing callable registration and invocation stay supported. `HostContext` adds optional trusted intent/session fields; new MCP, diff/review, and drain APIs are additive. Rollback to a binary that cannot read the new journal schema is unsupported without a database backup; document backup and same-key restart before upgrade. Do not archive until the dedicated fault campaign, minimum/latest SDK matrix, three-platform wheel smoke, and OpenSpec validation pass.

## Open Questions

- Which exact official SDK v2 release first exposes supported hooks sufficient for permit timing, no-redirect enforcement, streaming byte caps, and typed transport evidence? Determine with a minimal test against the lower bound before implementing the adapter; do not weaken invariants if it fails.
- What finite audit-spool byte cap and drain batch meet measured host workloads and fault behavior? Record measurements and defaults in docs and tests during implementation.
