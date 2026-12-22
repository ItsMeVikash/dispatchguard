## Context

The approved [proposal](proposal.md) covers FR-002/008/009/010 in [PRD §§6–8, 12.2, 13–16](../../../docs/PRD.md). The [23 locked decisions](grill-qa.md) resolve lifecycle, public API, capacity, output, and cross-thread behavior. Today `Runtime.invoke()` runs native preparation and synchronous targets via `asyncio.to_thread`; `prepare()` combines policy and durable dispatch, the target executor has no runtime-wide bound, returned awaitables are not awaited, and the registered execution/output limits are not enforced. The accepted [ADR-0013](../../../docs/adr/0013-two-phase-callable-admission-and-deadline.md) and [ADR-0014](../../../docs/adr/0014-bounded-callable-output-withholding.md) fix the boundary. ADR-0001/0002/0003/0005/0006/0011/0012 continue to govern durability, states, permits, FFI, async API, policy callbacks, and approvals. The planned [context](../../../docs/architecture/c4-context.md), [container](../../../docs/architecture/c4-containers.md), and [component](../../../docs/architecture/c4-components-callable-limits.md) views show the affected layers.

## Goals / Non-Goals

**Goals:** Execute sync and awaitable callable targets correctly; apply one finite absolute invocation deadline; preserve cancellation certainty and effectful replay safety; bound preflight, waiting, and active target work across event loops and threads; withhold unusable or oversized output without changing a known outcome; keep authorization, legal states, leases, journal ordering, permits, and redacted audit metadata in Rust.

**Non-Goals:** Full retry/idempotency behavior, durable audit delivery, MCP/framework adapters, streaming results, cross-process admission, Python sandboxing, or claims that cancellation stops downstream effects. The three contract hashes and approval token wire format remain unchanged.

## Decisions

### 1. Split preflight, admission, and final dispatch

The core adds a no-permit preflight that validates the request and runs guard and policy checks. It returns an opaque, runtime-bound preflight handle for an allowed call or the existing redacted `DENIED`/`AWAITING_APPROVAL` result. Preflight for `resume()` validates the pending token and arguments without consuming the nonce. A bounded Python coordinator then waits for capacity. On admission, Rust issues an invocation- and tool-bound lease and counts it against configured global and per-tool active limits. The final core phase requires the handle and lease, revalidates their binding, reruns current guard and policy or approval checks, checks remaining time, and only then commits `DISPATCHING` and issues the existing single-use permit. Approved resume still commits nonce use and `DISPATCHING` in one transaction. Two simultaneous resumes can pass preflight, but only one can commit the nonce and receive a permit.

Preflight callbacks can run twice and are treated as decision functions. A stale or late callback result does not carry dispatch authority. If the final policy check newly returns `REQUIRE_APPROVAL`, the core returns `AWAITING_APPROVAL` without journaling and Python releases the lease; the host later resumes with a fresh deadline. A direct native entry point must acquire a lease immediately or fail with a typed overload/invalid-permit outcome; it cannot call the journal/permit path without capacity. This implements PRD §7's core dispatch gate while leaving asyncio waiting to Python under §14.3. The preflight handle never contains raw arguments or an approval token.

### 2. Bound every work stage without blocking an event loop

Preflight native submissions use a separately bounded worker capacity and waiting count so a burst cannot create unlimited default-executor tasks before callable admission. Saturation is a core-issued `FAILED_PRE_DISPATCH`/`OVERLOADED` result. The callable admission coordinator is thread-safe and per `Runtime`; it applies finite trusted global active, per-tool active, and waiting limits with work-conserving FIFO among eligible calls. It removes cancelled and expired entries and never holds its lock across policy, disk I/O, callable execution, or output encoding. It bridges waiting futures to each caller's event loop without sharing loop-bound semaphores. The sync target pool is bounded independently of Python's default executor. Active leases are retained through target and output worker exit, including after a caller has received an uncertain result. Separate runtimes and processes do not share counts.

Finite numeric defaults for deadline, output bytes, preflight, active calls, and waiting entries are chosen from measured representative workloads, checked into configuration and documentation, and covered by 10× overload tests. Invalid host configuration raises a typed redacted error before admitting work. Registration-supplied contract limits are taken from the Rust-validated registry snapshot, not from mutable nested Python objects after registration.

### 3. Deadline and cancellation use the journal boundary

`HostContext` gains optional timezone-aware UTC `deadline`. At `invoke()` or `resume()` entry Python computes one monotonic deadline as the minimum of the host instant, finite runtime default, and Rust-validated contract `max_execution_time_ms`. `resume()` receives a fresh context; approval wait consumes no execution budget or active slot. Naive or malformed host deadlines are typed host errors; an already expired valid deadline is a redacted pre-dispatch result. Policy callback timeout is also capped by remaining invocation time. The final Rust call receives the remaining duration, not a wall clock value, and checks it before the durable write.

Before the commit, deadline expiry is core-issued `FAILED_PRE_DISPATCH` with a redacted deadline code, and caller cancellation is `CANCELLED_PRE_DISPATCH`. After the commit, timeout during unresolved execution is `UNKNOWN_AFTER_DISPATCH`; caller cancellation during unresolved execution is `CANCELLED_AFTER_DISPATCH`. Both uncertain results retain `unknown=true`, `DENY_RETRY` for effectful calls, and the unresolved-action guard. Python tracks a native final-phase call even if its caller is cancelled or its deadline expires; it inspects whether a permit was issued, consumes and finalizes any committed permit conservatively without starting the target, and never leaves a possible permit unowned. Repeated cancellation cannot interrupt required journal finalization. A late sync or async target result is discarded after the core has finalized uncertainty. Known success before output normalization is handled separately under decision 5.

The state transition table gains only the necessary legal pre-dispatch deadline/cancellation paths, including an expiry before schema validation if that can occur. State and retry outcomes are produced by Rust, not inferred from Python exception names. A target-raised `CancelledError` without caller cancellation is unknown evidence, while an ordinary target `Exception` remains `FAILED_REPORTED`.

### 4. Execute sync and awaitable targets under one permit

After the final core phase returns a committed permit, the Python callable adapter presents and consumes it immediately before target invocation. A synchronous callable runs in the bounded target pool. If any callable invocation returns an awaitable, the runtime awaits it on the caller's event loop before classifying success; an async callable object is supported even when its type is not a plain coroutine function. Identifiable async-generator functions are rejected at registration. An unexpected generator returned after dispatch is not iterated and maps to `UNKNOWN_AFTER_DISPATCH` with effectful replay protection; it never becomes an unawaited success or ordinary non-JSON withholding. An async task that suppresses cancellation retains its lease until exit. The adapter's event-to-state table is the new `python-callable-execution-limits` spec; existing MCP evidence is unchanged.

### 5. Normalize output without changing execution certainty

After definite callable success, Python encodes JSON-compatible output off the event loop with compact UTF-8 strict JSON, no custom `repr()` or coercion, and no non-finite or unsafe numeric values. It measures against the minimum of the finite runtime default and the Rust-registered contract `max_output_bytes`. The encoder checks byte and time budgets while producing output; if a blocking chunk outlives the caller budget, its worker and lease remain counted until exit. Oversized output, non-JSON output, and normalization-timeout output set `value=None`, `output_withheld=true`, and a stable `withheld_reason` of `OUTPUT_TOO_LARGE`, `OUTPUT_NOT_JSON`, or `OUTPUT_NORMALIZATION_TIMEOUT`. The execution state remains `SUCCEEDED` when the callable's success was already definitive. A `None` value without withholding remains distinguishable via the flag. Raw output never enters Rust audit or journal code.

PyO3 sends only a typed withholding indicator and reason to core finalization. Rust validates it, adds `output_withheld` to `ExecutionResult` and `AuditEvent`, and keeps retry/state logic unchanged by output availability. Python exposes only the Phase 3 result fields now; full PRD §14.1 result shape and audit delivery remain later work. This changes behavior for non-JSON-serializable return objects, which are no longer exposed directly.

### 6. FFI, testing, and evidence

The binding transports opaque preflight handles and leases, remaining duration, typed outcome evidence, and withholding metadata. It releases the GIL for native hashing, policy wait, and journal I/O, schedules disk-touching calls away from the event loop, and retains catch-unwind behavior. Before-commit panics fail closed with no permit; after-commit panics produce explicit unknown outcomes. Tests exercise invalid, denied, awaiting, expired, and overloaded zero-target paths; direct-native bypass attempts; policy changes while queued; approval replay and concurrent resume; cancellation at each boundary; sync/async late completion and slot retention; output canaries and caps; kill recovery; many loops and threads; 10× overload bounded memory/task count; and Linux, macOS, and Windows clean wheel suites. No new dependency is currently planned.

## Risks / Trade-offs

- **Double policy evaluation** → Keep callbacks bounded and document that they must be decision functions; only the final result can authorize dispatch.
- **Commit race after deadline** → Track the native outcome and finalize conservatively; recovery retains unknown if the process dies.
- **Callback or encoder cannot be force-stopped** → Keep bounded workers and admission leases counted until actual exit.
- **Two event loops race for one slot** → Use a thread-safe coordinator and core-verified lease; stress test under concurrent threads and tasks.
- **Post-hoc output cap does not bound callable allocation** → Document the limitation; bound normalization work and model-visible output.
- **Public behavior changes** → Document cancellation results and withheld non-JSON values in `README.md` and callable docs before release.

## Migration Plan

Add core preflight, lease, and finalization support behind the existing public async `Runtime.invoke()`/`resume()` shape, then move the Python path to those operations. Preserve old caller construction through optional `HostContext.deadline` and finite defaults; add optional runtime limit configuration. Update native stubs and existing tests alongside the binding, then remove or protect any direct native path that could bypass the lease. No journal schema migration is planned for this slice; the existing approval-nonce and dispatch transaction remains intact. Rollback before release reverts the new API and lease path as one change; an invocation already durably recorded as `DISPATCHING` still follows existing conservative recovery.

## Open Questions

No behavioral decision is pending. Implementation measurements determine the finite numeric defaults and are a required task before the configuration and docs are finalized. If a journal schema migration or new dependency proves necessary, stop and review its ADR impact before implementation.
