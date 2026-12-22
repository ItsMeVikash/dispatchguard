# Python callable execution and limits: locked decisions

This record captures project-owner answers for the `python-callable-execution-limits` OpenSpec change. Proposal, design, specs, ADRs, and tasks must use these decisions together with `docs/PRD.md`, `AGENTS.md`, and accepted ADRs. An unanswered question is not a decision.

The owner approved the scoped proposal after Q1–Q21, then approved ADR-0013 and ADR-0014 before they were copied into `docs/adr/`. Q22 and Q23 were resolved during design review and incorporated into those artifacts.

## Q1. Change scope

**Question:** Should this change cover the complete PRD Phase 3 callable slice—sync and async targets, deadlines and cancellation, bounded global/per-tool admission, and output withholding (FR-002/008/009/010)—with retry/idempotency and audit delivery in later changes?

**Decision:** Yes. Cover the complete Phase 3 callable slice. Leave full retry/idempotency and audit delivery to later changes.

## Q2. Admission and final dispatch boundary

**Question:** Should the design use a no-permit Rust policy preflight, then bounded Python admission, then a Rust recheck of guard, policy, and approval immediately before the durable `DISPATCHING` write and permit?

**Decision:** Yes. Use the two-phase preflight and final core recheck. Policy may run twice; a preflight result never authorizes dispatch by itself. Approval wait holds no admission slot, and resume follows the same boundary with its fresh deadline.

## Q3. Absolute deadline API

**Question:** Where should the required absolute deadline live in the Python API?

**Decision:** Add a timezone-aware UTC deadline to trusted `HostContext` for `invoke()`. `resume()` receives a fresh context with a new deadline. Python converts it once to a monotonic asyncio deadline and caps it by the registered contract's `max_execution_time_ms`. Approval wait is excluded.

## Q4. Default deadline and existing callers

**Question:** Should `HostContext.deadline` be optional with a finite runtime-configured default applied at invocation entry, and with explicit and contract limits only shortening that budget?

**Decision:** Yes. Preserve existing callers with an optional field and finite runtime default. Every invocation receives an effective absolute deadline.

## Q5. Deadline and cancellation outcomes

**Question:** How should deadline expiry and caller cancellation map to execution states around the durable dispatch boundary?

**Decision:** Before `DISPATCHING`, deadline expiry is `FAILED_PRE_DISPATCH` with a redacted deadline reason, and caller cancellation is `CANCELLED_PRE_DISPATCH`. After `DISPATCHING`, deadline expiry while execution is still unresolved is `UNKNOWN_AFTER_DISPATCH`, and caller cancellation while execution is unresolved is `CANCELLED_AFTER_DISPATCH`. Both post-dispatch uncertain outcomes set `unknown=true` and preserve the effectful unresolved-action guard. Q14 covers a definitive result already observed before output normalization times out.

## Q6. Callable output representation and withholding

**Question:** How should callable results be measured for `max_output_bytes`, and what happens to oversized or non-JSON-serializable results?

**Decision:** Measure compact UTF-8 JSON output bytes after the callable returns; do not use custom `repr()` or string coercion. A completed callable retains `SUCCEEDED` if its value exceeds the cap or cannot be serialized, but the value is withheld and a redacted reason is reported. This changes the exposure of arbitrary Python object results.

## Q7. Default output cap

**Question:** Should the runtime apply a finite, host-configurable default output cap when the contract omits `max_output_bytes`, with a contract cap allowed only to lower it?

**Decision:** Yes. Choose the default after measurement and document it. Omitted contract limits do not imply unlimited model-visible output.

## Q8. Admission overload result

**Question:** What should happen when global or per-tool capacity and its bounded queue are full?

**Decision:** Return a core-issued `FAILED_PRE_DISPATCH` result with stable redacted `OVERLOADED` reason, zero target calls, and no `DISPATCHING` row. Invalid host configuration remains a typed host error.

## Q9. Admission configuration and ownership

**Question:** Should trusted runtime configuration set global and per-tool active-call slots plus bounded queue capacity, with finite measured defaults and slot retention until a sync worker actually exits?

**Decision:** Yes. A queued call has no permit, leaves the queue on cancellation or deadline, and acquires its slot before the final core check. A timed-out or cancelled synchronous worker retains its slot until it returns.

## Q10. Async task ownership after caller cancellation

**Question:** If an async callable catches cancellation and keeps running after the caller receives a post-dispatch result, should its admission slot remain occupied until it actually exits?

**Decision:** Yes. Finalize and return the core-issued unknown or cancelled outcome promptly, discard any late value, and retain the async slot until task exit.

## Q11. Deadline race with final native commit

**Question:** Should the final Rust phase receive the remaining deadline budget, check it before the journal commit, and have Python track the native outcome if the caller times out during that phase?

**Decision:** Yes. Python waits for the native phase's outcome rather than abandoning a possible permit. If `DISPATCHING` committed after the caller's deadline, it finalizes conservatively without starting the target and preserves the unknown guard.

## Q12. Supported callable forms

**Question:** Which Python target forms should the slice execute?

**Decision:** Accept synchronous callables and any callable whose returned value is awaitable, including `async def` and async `__call__` objects. Run synchronous invocation work in bounded workers and await returned awaitables on the event loop. Async generators and streaming results remain unsupported.

## Q13. Public result expansion

**Question:** Should this change add only the public result fields required for Phase 3, leaving the full PRD result shape to later retry and audit changes?

**Decision:** Yes. Add `output_withheld`, `withheld_reason`, and stable redacted timeout and overload reasons. Leave full outcome-certainty, model-message, and audit-delivery fields to their FR-007 and FR-011 changes.

## Q14. Deadline during output normalization

**Question:** If the callable definitively returns before the deadline but JSON normalization exceeds the remaining time, should the runtime preserve success and withhold output?

**Decision:** Yes. Preserve `SUCCEEDED` and withhold the value with redacted `OUTPUT_NORMALIZATION_TIMEOUT`. Only timeout while callable execution remains unresolved is `UNKNOWN_AFTER_DISPATCH`.

## Q15. Output metadata across the native boundary

**Question:** Should Python encode and bound output, then pass only withholding metadata to Rust so the core constructs the final result and redacted audit event?

**Decision:** Yes. Raw output stays in Python. Rust receives only `output_withheld` and a stable reason and records that metadata in its result and audit event. Full audit delivery remains FR-011 work.

## Q16. Public cancellation behavior

**Question:** Should cancelled `invoke()` and `resume()` calls return an `InvocationResult` with the appropriate cancellation state after cleanup, rather than propagate `asyncio.CancelledError`?

**Decision:** Yes. Return `CANCELLED_PRE_DISPATCH` or `CANCELLED_AFTER_DISPATCH` as applicable, including under repeated cancellation while required journal finalization runs.

## Q17. Target-side async cancellation evidence

**Question:** If an async target itself raises `asyncio.CancelledError` without host caller cancellation, how should it be classified?

**Decision:** Classify it as `UNKNOWN_AFTER_DISPATCH`, not caller cancellation or a definite failure. Ordinary target `Exception` remains `FAILED_REPORTED`; an effectful unknown retains its guard.

## Q18. Core-verifiable admission

**Question:** Should final Rust dispatch require an opaque admission lease bound to invocation and tool, with Python owning queue waiting and cancellation and Rust verifying and counting active leases?

**Decision:** Yes. A direct native caller cannot bypass active-call capacity. Python owns asynchronous waiting and cancellation; Rust verifies the lease before durable dispatch and permit issuance.

## Q19. Scope of global capacity

**Question:** Does global concurrency mean all tools on one `Runtime` instance, with per-tool limits inside it, rather than capacity shared across processes or runtime instances?

**Decision:** Yes. Scope global and per-tool capacity to one `Runtime` instance and document that separate instances and processes have separate counters.

## Q20. Bounded queue scheduling

**Question:** What admission order should apply when the oldest queued call's tool is full but another queued call's tool has a free slot?

**Decision:** Use work-conserving FIFO among eligible calls. Remove cancelled and expired entries immediately. Do not claim tenant fairness.

## Q21. Concurrent event loops and threads

**Question:** Should one `Runtime` support concurrent `invoke()` calls from different asyncio event loops in different Python threads, with shared per-runtime capacity?

**Decision:** Yes. The admission coordinator must be thread-safe rather than bound to one event loop. Concurrent loops and threads share the same runtime-wide and per-tool limits.

## Q22. Bounded preflight work

**Question:** Should native policy preflight have its own bounded active and waiting capacity so a flood cannot queue unlimited work before callable admission?

**Decision:** Yes. Saturation returns redacted `OVERLOADED` before policy as a protective resource limit. The final core authorization check remains mandatory immediately before durable dispatch.

## Q23. Unexpected async-generator evidence

**Question:** How should the runtime handle an identifiable async-generator function or an unexpected generator returned after dispatch?

**Decision:** Reject an identifiable async-generator function at registration before any call. If another callable unexpectedly returns an async generator after dispatch, do not iterate it or report success; classify the invocation as `UNKNOWN_AFTER_DISPATCH` and preserve the effectful guard. This special case takes precedence over Q6's general non-JSON-output withholding rule.
