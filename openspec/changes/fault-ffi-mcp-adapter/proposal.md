## Why

The callable path has local and three-platform evidence, but the [PRD §15.1 fault matrix](../../../docs/PRD.md) still lacks full journal-step, FFI panic, and many-thread campaigns. The next build stage also needs a real official-SDK MCP adapter; the owner chose to include its full executable conformance suite, drift review, safe retry/idempotency, and audit delivery in one sequential change. This proposal uses the [locked decision record](grill-qa.md) and the [current technical context](../../project.md).

## What Changes

- Complete Step 5 callable/core fault and FFI evidence first: kill at every journal transition, deterministic journal/audit failures, 10,000-case panic and fuzz campaign, many-thread stress, and measured 10× overload. Repair only defects these tests expose before starting MCP work.
- Add a host-configured MCP Streamable HTTP adapter using the official Python SDK v2 for the 2026-07-28 stateless path and configurable legacy fallback. Discover tools into trusted contracts, classify observable transport events, enforce the existing authorization, admission, deadline, journal, permit, output, and guard boundaries, and run the shared suite against both protocol paths. Host-configured allowlisted HTTPS is the only production network path; loopback HTTP is test-only. No shell or stdio server installation.
- Implement FR-016 durable tenant/tool contract pins, structural reject and semantic review defaults, trusted diff/review, and final drift checks; preserve the documented definition-swap race.
- Implement the FR-007 MCP retry matrix and provider-enforced same-key idempotency, with Rust authorization of each bounded attempt, original-deadline enforcement, and conservative denial for ambiguous effectful calls without a provider guarantee.
- Implement FR-011 redacted audit delivery with an encrypted bounded local spool. Commit effectful pre-dispatch audit evidence atomically with `DISPATCHING`; keep post-dispatch delivery failure from changing execution certainty.
- Publish the adapter evidence table, protocol-version and error-code mappings, fault results, wheel/SDK-minimum and latest test evidence, and public limitations. **BREAKING:** the trusted host context and registration/review surfaces gain fields and APIs; existing callable invocation behavior remains subject to regression tests.

## Capabilities

### New Capabilities

- `mcp-tool-execution`: Official-SDK modern and legacy HTTP tool discovery and permit-gated execution, including transport evidence and input-required handling.
- `contract-drift-review`: Durable per-hash pins, drift policy, structured diff, and authenticated review.
- `retry-idempotency`: Core-owned retry decision matrix and MCP provider-enforced same-key delivery.
- `audit-delivery`: Redacted audit schema, atomic pre-dispatch persistence, encrypted bounded spool, and host drain/ack.
- `fault-ffi-evidence`: Reproducible fault, crash, panic, concurrency, and overload acceptance gates for the callable/core and MCP paths.

### Modified Capabilities

- `durable-tool-dispatch`: Add atomic audit/dispatch and attempt-aware recovery requirements.
- `native-python-boundary`: Add MCP evidence, retry, drift, audit, and panic-safe boundary requirements.
- `trusted-tool-contracts`: Add trusted MCP discovery identity and server-target binding requirements.

## Impact

**Requirements:** FR-003, FR-007, FR-011, FR-013, FR-016, and FR-022, with regression coverage for FR-001/002/004/005/006/008/009/010/012/014; PRD §§5.6, 7–12, 14–15. **Layers:** Rust core owns state, hashes, drift pins, retry authority, audit/journal transactions, and permits; PyO3 remains a thin panic-contained boundary; Python owns the official-SDK transport, bounded credential provider, asyncio scheduling, and host APIs. The reference implementation and conformance vectors may gain test-only cases. CI gains dedicated full fault campaigns plus the existing per-wheel smoke gate. The dependency policy gains a justified bounded official `mcp` SDK v2 requirement and a vetted encryption primitive; exact versions, Python compatibility, and licenses must be checked at implementation time.

**Invariants:** AGENTS.md §2 items 1–12 remain hard gates: unknown outcomes and MCP `isError` retain their evidence classes; effectful replay stays blocked unless the PRD's provider-enforced same-key conditions hold; `UNKNOWN` effect stays effectful; final core authorization, durable audit/`DISPATCHING`, and single-use permits precede every adapter write; approvals remain bound; raw secrets stay out of durable and model-visible surfaces; hashes stay JCS-deterministic; panics stay contained; no exactly-once, rollback, or multi-replica claim is added. AGENTS.md §9 was revised with owner approval to allow scoped host-configured MCP HTTPS.

**ADR impact:** Required. This changes MCP negotiation/evidence, core retry and idempotency, tenant-scoped drift persistence and review, audit encryption and journal atomicity, the FFI/public API boundary, dependency set, and fault CI gates. It does not change the existing approval-token bytes or contract-hash algorithm; those formats need regression tests. The ADRs and cross-boundary C4 design must be accepted before implementation.

**Primary risks and limits:** The combined change is large; tasks must enforce Step 5 before Step 6 and keep each boundary independently reviewable. An MCP definition may change between the final check and `tools/call` because the protocol carries no definition hash. SDK-managed legacy sessions add disconnect ambiguity. Local SQLite remains single-writer; an audit spool is not a remote delivery guarantee. No MRTR continuation, Tasks reconciliation, stdio, shell installation, standalone gateway, or second framework adapter is included.
