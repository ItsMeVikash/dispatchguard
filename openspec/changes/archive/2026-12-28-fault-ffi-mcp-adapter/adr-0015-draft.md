# ADR-0015: Trusted official-SDK MCP transport boundary

**Date**: 2026-12-22
**Status**: proposed
**Deciders**: Project owner

## Context

FR-003 requires the official Python MCP SDK v2 and 2026-07-28 Streamable HTTP, while the existing runtime only executes Python callables. MCP tool definitions, annotations, response content, and transport errors are untrusted. The core must issue a permit after durable `DISPATCHING` and before the first tool-call request byte; the SDK must expose enough transport evidence to classify errors conservatively.

## Decision

The host registers an immutable server ID, tenant scope, allowlisted HTTPS endpoint, explicit proxy policy, bounded credential provider, fallback policy, and trusted header/path allowlist. The Python adapter uses only the official SDK client. It rejects redirects and implicit environment proxies, validates the configured origin at every connection, and permits loopback HTTP only in tests. No model field chooses the endpoint, credentials, or identity. Discovered IDs are `<server-id>/<tool-name>`; the trusted target identifier affects the local contract hash. A discovered `x-mcp-header` path/name not on the trusted allowlist fails registration or refresh. The MCP-only schema profile recognizes this keyword solely at spec-valid statically reachable primitive paths after trusted allowlist validation; callable schemas and all other unknown keywords keep FR-004's rejection rule.

The adapter negotiates the modern stateless protocol through SDK discovery. Legacy fallback is allowed with a redacted warning by default and can be denied by trusted configuration; the negotiated version enters each audit event. Neither path advertises elicitation or sampling. The adapter does not install stdio or shell servers. Only `tools/call` is permit-gated; discovery may occur before a permit but cannot execute a tool.

The core accepts a typed transport evidence code, not a free-form exception string. Evidence classification is fixed in the adapter table and tested with the official SDK: proven DNS/connect/TLS failure before any request byte is `FAILED_PRE_DISPATCH`; request write followed by reset, timeout, or stream cut, intermediary 5xx, and any unclassified error are `UNKNOWN_AFTER_DISPATCH`; a verified protocol rejection before tool processing is `FAILED_PRE_DISPATCH` with `SERVER_REJECTED`; `isError` is `FAILED_REPORTED`; a complete valid result is `SUCCEEDED`; unexpected input required is `FAILED_REPORTED` with `UNSUPPORTED_INPUT_REQUEST`. The error table may list only codes checked against the 2026-07-28 specification. Legacy disconnects are ambiguous after possible write. If the SDK cannot expose proof of no write, the adapter classifies the outcome as unknown.

The official SDK must support a narrow, tested hook for permit timing and request/response byte caps without forking or rewriting its client. If the installed release cannot provide it, implementation pauses for an explicit architecture review; no unjournaled call is allowed.

## Alternatives Considered

### Custom MCP transport
- **Pros**: Direct control of byte timing and errors.
- **Cons**: Violates AGENTS.md and duplicates a protocol client.
- **Why not**: The PRD explicitly requires the official SDK.

### Trust SDK exception names as proof of pre-dispatch failure
- **Pros**: Little adapter work.
- **Cons**: A raised exception does not prove no request byte was written.
- **Why not**: Outcome certainty requires observed transport evidence.

## Consequences

### Positive
- One host-owned network authority boundary and one core-owned dispatch boundary apply to both protocol paths.
- Unknown outcomes stay unknown when the SDK cannot prove a safer classification.

### Negative
- Some SDK failures will be classified conservatively as unknown.
- SDK releases must be tested for hooks, modern and legacy negotiation, and exact exception behavior.

### Risks
- Redirects, proxy defaults, and mirrored header parameters could leak credentials or arguments; enforce the trusted endpoint, proxy, and header/path policies with network tests.
- A definition can change between drift check and call because `tools/call` carries no hash; keep the documented residual race.
