# ADR-0017: Durable tenant-scoped MCP contract review

**Date**: 2026-12-22
**Status**: proposed
**Deciders**: Project owner

## Context

FR-016 requires independent policies for server structural, server semantic, and developer-owned local hashes. The current registry computes the three hashes but has no persistent pin or review. An MCP server can change model-visible text or security-relevant schema fields between discovery and use.

## Decision

The SQLite journal stores approved three-hash pins and append-only review history by tenant and stable tool ID. Discovery builds a candidate trusted contract from the server definition and trusted host classification; server annotations remain untrusted. Structural drift defaults to REJECT, semantic drift to REQUIRE_REVIEW, and local changes follow an audited developer-owned version policy. ACCEPT_WITH_AUDIT for semantic drift is available only for read-only tools or an explicit development profile. A structural override, if configured, still requires trusted policy; it cannot come from the server or model.

`Runtime.diff(tool_id)` returns a redacted, structured comparison of pinned versus observed hashes and field categories. `Runtime.review(tool_id, reviewer)` accepts a host-authenticated reviewer allowed for that tenant/tool and compare-and-swaps the exact observed hashes and contract version with its audit event in one transaction. A newer observation invalidates an older review. Pins survive restart and tenant A cannot read or alter tenant B's pins.

The adapter checks at registration, at cached-list expiry according to the negotiated result's cache metadata, and before every DESTRUCTIVE call when configured. It asks Rust for a final drift decision immediately before dispatch. Drift denial produces no permit or target call. Because the MCP protocol does not include a contract hash on `tools/call`, a swap after that check remains possible and must be documented.

## Alternatives Considered

### Pin only in Python memory
- **Pros**: Simple cache.
- **Cons**: Restart loses the security decision.
- **Why not**: The owner required durable tenant/tool pins.

### Automatically accept description changes
- **Pros**: Fewer review prompts.
- **Cons**: Model-visible text is a tool-poisoning surface.
- **Why not**: PRD §10 defaults semantic changes to review.

## Consequences

### Positive
- Review authority and current hashes remain durable and tenant-scoped.
- A stale review cannot pin a later server definition.

### Negative
- Refresh and pre-call checks add latency and may block an otherwise usable tool.

### Risks
- The final-check-to-call race cannot be eliminated without a protocol-level definition binding.
