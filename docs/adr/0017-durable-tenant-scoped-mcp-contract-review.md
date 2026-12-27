# ADR-0017: Durable tenant-scoped MCP contract review

**Date**: 2026-12-22
**Status**: accepted
**Deciders**: Project owner

## Context

FR-016 requires independent policies for structural, semantic, and local hashes. The registry computes three hashes but has no persistent pins or review. MCP definitions can change between discovery and use.

## Decision

SQLite stores approved three-hash pins and append-only review history by tenant and stable tool ID. Discovery builds a candidate trusted contract from the server definition and host classification; server annotations grant no authority. Structural drift defaults to REJECT, semantic drift to REQUIRE_REVIEW, and local changes follow an audited developer-owned version policy. Semantic ACCEPT_WITH_AUDIT is limited to read-only tools or an explicit development profile.

`Runtime.diff(tool_id)` returns a redacted structured comparison of pinned and observed hashes and field categories. `Runtime.review(tool_id, reviewer)` accepts a host-authenticated reviewer allowed for that tenant/tool and compare-and-swaps the exact observed hashes and contract version with an audit event in one transaction. Newer observations invalidate older review. Pins survive restart and are tenant-isolated.

The adapter checks at registration, cached-list expiry using negotiated cache metadata, and per DESTRUCTIVE call when configured. Rust makes the final drift decision immediately before dispatch. Drift denial yields no permit or target call. `tools/call` has no contract hash, so a swap after the check remains possible.

## Alternatives Considered

### Python-only pins
- **Pros**: Simple cache.
- **Cons**: Restart loses review state.
- **Why not**: The owner requires durable pins.

### Accept description changes silently
- **Pros**: Fewer reviews.
- **Cons**: Model-visible text can be poisoned.
- **Why not**: PRD §10 defaults semantic drift to review.

## Consequences

### Positive
- Review decisions survive restart and remain tenant-scoped.
- Stale review cannot pin a newer definition.

### Negative
- Refresh and pre-call checks add latency and may block tools.

### Risks
- The final-check-to-call race cannot be eliminated without protocol support.
