## Context

The current repository is a single Rust binary. The [proposal](proposal.md) creates the first executable slice across Rust, PyO3, Python, SQLite, and wheel CI. It covers the minimum dispatch and recovery behavior of PRD FR-005–FR-007, FR-013–FR-014, and FR-022 while Gates A and B run in parallel. The authoritative constraints are [PRD](../../../docs/PRD.md) sections 5, 7, 8, 12, 14–15, the [project context](../../project.md), and [AGENTS.md](../../../AGENTS.md) sections 2–12. The project context is still a proposed draft.

The design remains **provisional** pending the concrete transition, journal-schema, and scope-key details noted below. The project owner accepted [ADR-0001 through ADR-0008](../../../docs/adr/README.md), covering durability and recovery, state certainty, permit consumption, minimal policy and guard, FFI handling, the async Python invocation API, version policy, and the first wheel matrix. The [project context](../../project.md) is accepted. Exact dependency versions and Rust MSRV still require metadata checks during implementation.

## Goals / Non-Goals

**Goals:** Prove the durable pre-dispatch boundary, explicit ambiguous outcome, restart recovery, conservative replay block, authenticated resolution, and safe Python/Rust crossing with one synchronous Python callable. Build and clean-install-test wheels for every platform claimed by the slice.

**Non-Goals:** Full contract hashing and drift policy, approval tokens, general policy administration, async callable scheduling and limits, MCP transport, a framework adapter, distributed deduplication, or P1/P2 features. The slice must not advertise production readiness or a passed validation gate.

## Decisions

### Boundaries and trust flow

The host supplies identity, tool registration, effect class, failure semantics, scope computation, and the policy decision source. Model text and callable arguments cannot supply or override identity or effect class. Python owns the callable and its scheduling; Rust owns checks, states, journal records, permits, retry decisions, and resolution records. The binding only converts data and maps errors. This preserves the approved dependency direction and prevents Python from becoming a second implementation of execution semantics.

```mermaid
C4Container
  title DispatchGuard walking skeleton boundaries
  Person(host, "Host application", "Trusted identity and actor source")
  System_Ext(target, "Python callable", "May cause an external effect")
  System_Boundary(dispatchguard, "DispatchGuard in host process") {
    Container(api, "Python API and callable adapter", "Python", "Schedules and invokes")
    Container(binding, "Native binding", "PyO3", "Converts and contains panics")
    Container(core, "Execution core", "Rust", "Checks, states, permits, recovery")
    ContainerDb(journal, "Invocation journal", "SQLite", "Durable local records")
  }
  Rel(host, api, "Supplies trusted context and call")
  Rel(api, binding, "Uses")
  Rel(binding, core, "Calls")
  Rel(core, journal, "Commits")
  Rel(api, target, "Invokes with consumed permit")
```

This is a component view of one embedded process, not separate deployed services. The journal is a local persistence boundary. The callable can perform remote effects, so local cancellation or process failure cannot prove they stopped.

### Dispatch and recovery sequence

The core rejects an unknown tool or invalid strict JSON before dispatch. It checks the unresolved-action key and evaluates a trusted, fail-closed policy immediately before the durable `DISPATCHING` commit. If required information or the commit is unavailable, it issues no permit and the callable invocation count stays zero. A successfully committed record permits one invocation only. The adapter presents the opaque invocation-bound permit; the core verifies and consumes it when the call is finalized. No adapter may finalize without the matching permit.

Once `DISPATCHING` is durable, a missing definitive outcome is `UNKNOWN_AFTER_DISPATCH` for an effectful tool. The state and `DENY_RETRY` decision remain explicit in the result. Finalization writes the result and, for ambiguous effectful calls, an `UnresolvedAction` in the journal. Startup converts every unfinished `DISPATCHING` record to unknown and creates its guard record. The key is `(tenant_id, tool_id, scope_key)`, not an arguments hash, so rewording does not evade the block. Effect class `UNKNOWN` is effectful. A reported failure with `failure_semantics = UNKNOWN` also creates the block. The minimal host-only `resolve(record_id, outcome, actor)` records an authenticated actor and one of `APPLIED`, `NOT_APPLIED`, or `ABANDONED` before the key can be unblocked. Authentication belongs to the host; model output cannot nominate the actor.

ADR-0001 through ADR-0004 govern the approved journal schema and durability settings, walking-skeleton transition table, permit consumption, and minimal guard. The host-registered scope-key function runs in Python after Rust validation; the core HMACs its result and checks the guard before dispatch. No transition may be silently treated as a no-op. The first release exposes only the subset of the full state model that it can enforce without weakening PRD section 5.4.

### Callable evidence table

| Observable event | State and replay consequence |
| --- | --- |
| Invalid request, policy denial, guard block, or journal failure before the callable starts | Pre-dispatch rejection or typed failure; callable count zero and no permit. |
| Callable completes and returns a valid result | `SUCCEEDED`; effectful calls are not automatically replayed. |
| Callable starts and raises an error | `FAILED_REPORTED`; use trusted failure semantics. With `UNKNOWN` semantics and an effectful tool, deny retry and create an unresolved action. |
| Caller loses the result after the callable starts, or a panic occurs after `DISPATCHING` | `UNKNOWN_AFTER_DISPATCH` for effectful tools; deny retry and create an unresolved action. |
| Process restarts with `DISPATCHING` unfinished | Recover to `UNKNOWN_AFTER_DISPATCH` with an unresolved action for effectful tools. |

There is no MCP evidence mapping in this change. The Python adapter must never infer a proven pre-dispatch failure merely from a timeout after invocation began.

### FFI and event-loop behavior

Arguments cross as strict JSON bytes with one serialization per call. Native journal I/O and large validation release the GIL. Any native call that may touch disk runs off the asyncio event loop if exposed through an async-facing API. Rust errors map to stable Python exception classes and codes without raw arguments, results, or secrets. Every PyO3 entry point contains panics: before durable `DISPATCHING`, fail closed with a typed error; afterward preserve an unknown outcome. The host process must not abort. The core has `#![forbid(unsafe_code)]`, no embedded async runtime or global mutable state, and a `Send + Sync` runtime handle.

### Delivery and external choices

Keep exactly two Rust crates and use maturin for the Python extension. Choose dependency versions and the minimum Python version after checking the official MCP SDK requirement, licenses, and current package metadata. Document the Rust MSRV policy. Claim only wheel platforms for which CI builds, clean installs, and FFI-inclusive tests pass. Gate D additionally needs the PRD's local p95, event-loop stall, and panic-containment evidence; a successful build alone is insufficient.

## Risks / Trade-offs

- **Minimal checks become a bypass** → Require every permit path to pass the same core checks; test denied and guard-blocked zero invocation.
- **Crash after effect, before final journal commit** → Recover unfinished `DISPATCHING` as unknown, persist a guard record, and test kills at each journal step.
- **Final state or guard commit fails** → Do not report a confirmed safe-to-retry result; specify conservative recovery in the journal ADR and fault tests.
- **Scope key is too broad or too narrow** → Bind it to a trusted registered contract and test reworded arguments and tenant isolation; settle the exact interface in an ADR.
- **Host-only resolution is misused** → Require authenticated host actor context and record the decision; never accept model-supplied actor identity.
- **Blocking I/O or panic crosses FFI** → Release the GIL, keep disk work off the event loop, and exercise panic injection before and after dispatch.
- **Wheel configuration overstates support** → Test clean installation and integration on each claimed platform; narrow claims if Gate D evidence fails.

## Migration Plan

There is no released API or data schema to migrate. Replace the `Hello, world!` scaffold only after the specifications and ADRs are accepted. The first journal schema is new; its version and recovery behavior must be documented before writes occur. A failed rollout can stop new dispatches and retain the journal for conservative recovery; it must not erase unresolved records or silently replay calls.

## Open Questions

The planning design gates are resolved by ADR-0001 through ADR-0008 and the accepted project context. Dependency versions and the Rust MSRV follow the verification policy in ADR-0007 during implementation. Any newly discovered conflict with the PRD or invariants still stops the affected work.
