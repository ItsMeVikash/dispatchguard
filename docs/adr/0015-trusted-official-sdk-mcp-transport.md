# ADR-0015: Trusted official-SDK MCP transport boundary

**Date**: 2026-12-22
**Status**: accepted
**Deciders**: Project owner

## Context

FR-003 requires the official Python MCP SDK v2 and 2026-07-28 Streamable HTTP, while the existing runtime only executes Python callables. MCP definitions, annotations, response content, and transport errors are untrusted. The core must issue a permit after durable `DISPATCHING` and before the first tool-call request byte.

## Decision

The host registers an immutable server ID, tenant scope, allowlisted HTTPS endpoint, explicit proxy policy, bounded credential provider, fallback policy, and trusted header/path allowlist. The Python adapter uses the official SDK. It rejects redirects and implicit environment proxies, validates the origin at each connection, and permits loopback HTTP only in tests. Discovered IDs are `<server-id>/<tool-name>`; the trusted target identifier affects the local hash. A discovered `x-mcp-header` path/name not on the trusted allowlist fails registration or refresh. The MCP-only schema profile recognizes this keyword solely at spec-valid statically reachable primitive paths after trusted allowlist validation; callable schemas and all other unknown keywords keep FR-004's rejection rule.

The SDK negotiates modern stateless transport. Legacy fallback is allowed with a redacted warning by default and can be denied by trusted configuration. The negotiated version enters audit events. Neither path advertises elicitation or sampling. Discovery may precede a permit, but `tools/call` requires one.

The core accepts a typed transport evidence code. Proven DNS/connect/TLS failure before any request byte is `FAILED_PRE_DISPATCH`; write then reset, timeout, or stream cut, intermediary 5xx, and unclassified errors are `UNKNOWN_AFTER_DISPATCH`; verified protocol rejection before processing is `FAILED_PRE_DISPATCH` with `SERVER_REJECTED`; `isError` is `FAILED_REPORTED`; complete valid result is `SUCCEEDED`; unexpected input required is `FAILED_REPORTED` with `UNSUPPORTED_INPUT_REQUEST`. Only errors verified against the 2026-07-28 specification may appear in the table. Legacy disconnects are ambiguous after possible write. Without proof of no write, classification is unknown.

An official SDK hook must support permit timing and request/response byte caps without forking the client. If a supported hook cannot establish the required boundary, implementation pauses for explicit architecture review; it may never send an unjournaled tool call.

## Alternatives Considered

### Custom MCP transport
- **Pros**: Direct byte timing and error control.
- **Cons**: Duplicates the protocol client and violates AGENTS.md.
- **Why not**: The PRD requires the official SDK.

### Trust SDK exception names as pre-dispatch proof
- **Pros**: Little adapter work.
- **Cons**: An exception does not prove no byte was written.
- **Why not**: Certainty requires observed evidence.

## Consequences

### Positive
- Host network authority and core dispatch checks apply to modern and legacy paths.
- Unproven outcomes stay unknown.

### Negative
- Some SDK failures are conservatively unknown.
- SDK releases need hook, negotiation, and error tests.

### Risks
- Redirects, proxies, and mirrored headers could leak secrets; enforce trusted policies with network tests.
- A definition swap after the drift check remains possible because `tools/call` carries no hash.
