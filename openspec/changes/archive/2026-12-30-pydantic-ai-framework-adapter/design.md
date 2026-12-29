## Context

The [proposal](proposal.md) covers FR-015 and the FR-007 model replay boundary in [PRD §§5.5, 14.2](../../../../docs/PRD.md). The current `Runtime.invoke(tool_id, arguments, context)` and `resume(invocation_id, token, arguments, context)` are async and return `InvocationResult(state, retry_decision, unknown, unresolved_record_id, value, reason_code, approval_request, output_withheld, ...)`. `HostContext` contains trusted principal, agent, tenant, deadline, intent, and session values. The core already owns policy, `DISPATCHING`, permits, retry, guard, and `resolve()`; the framework must not duplicate these decisions. This design follows [ADR-0019](../../../../docs/adr/0019-pydantic-ai-guarded-tool-boundary.md), the [locked decisions](grill-qa.md), and [C4 context](../../../../docs/architecture/c4-context-pydantic-ai.md) and [containers](../../../../docs/architecture/c4-containers-pydantic-ai.md).

Official [Pydantic toolset documentation](https://ai.pydantic.dev/toolsets/) and [source](https://github.com/pydantic/pydantic-ai/blob/main/pydantic_ai_slim/pydantic_ai/toolsets/abstract.py) expose async `get_tools`/`call_tool`, a `ToolDefinition`, and a tool argument validator. [Tool failure documentation](https://ai.pydantic.dev/tools-toolsets/tools-advanced/) says `ToolFailed` produces `outcome='failed'` without consuming a retry budget; `ModelRetry` and per-tool timeout produce retry feedback. [Deferred-tool documentation](https://ai.pydantic.dev/deferred-tools/) permits host-supplied results but does not authenticate them. The comparison candidate, [OpenAI Agents SDK](https://openai.github.io/openai-agents-python/tools/), has an async custom `FunctionTool` hook and a default tool error formatter; it does not supply a stronger native unknown carrier for this change.

## Goals / Non-Goals

**Goals:** Route every parsed executable tool call in a guarded Pydantic agent through Runtime; preserve unknown and uncertain reported-failure states; block model replay through the core guard; connect approval without trusting Pydantic approval flags; keep final authorization, journal ordering, permits, and secrets in existing layers; test callable and reviewed MCP tools.

**Non-Goals:** New core states, transport retry rules, MCP error-code classifications, journal schema, approval-token format, second framework, new target adapter, P1/P2 features, publication or production-readiness claim. The adapter does not guarantee what a remote target does after local cancellation.

## Decisions

### 1. Guarded toolset and trusted definitions

Implement a small `AbstractToolset` for an explicit allowlist of already registered Runtime tool IDs. `get_tools` reads a new read-only Runtime projection of the validated registered contract; it does not discover or register targets. Names exposed to Pydantic are stable and collision-checked, while the mapping to DispatchGuard IDs remains trusted host configuration. Use a permissive pass-through argument validator where supported so DispatchGuard, rather than Pydantic's model-facing schema, makes the final schema and policy decision. `call_tool` obtains `HostContext` from a trusted host callback, calls `await Runtime.invoke`, and maps its result. A guarded-agent builder or setup check rejects direct function tools, executable third-party toolsets, and executable capabilities not routed through this toolset. Output tools need explicit review so an executable output function cannot be mistaken for a guarded target.

The read-only projection must not expose credentials, policy callbacks, raw arguments, results, approval tokens, or permit objects. For MCP it must expose only reviewed/registered contract definitions, and invocation still performs the existing refresh and drift checks. Model-visible tool descriptions remain untrusted data; no safety conclusion is drawn from their wording.

### 2. Raw argument boundary

Where Pydantic supplies a raw JSON string in its `ToolCallPart`, a guarded pre-validation hook sends that string to a narrow Rust strict-JSON validator before Pydantic converts it to a dict. It rejects duplicate keys, NaN/Infinity, and integers outside the safe range without dispatch; the hook does not decide policy or retry. The subsequent `Runtime.invoke` still validates the parsed argument dict against the current contract. If Pydantic supplies only parsed arguments, the hook cannot prove original byte form; document that limit and test that all calls that could execute still enter Runtime. If the selected release lacks the required hook ordering, fail the implementation gate and revisit this design before coding around private framework internals.

### 3. Result and framework evidence table

Rust computes `effect_uncertain`, `do_not_retry`, and a fixed, short, redacted `model_message` from trusted state, effect, failure semantics, and retry decision. PyO3 and `InvocationResult` only carry these fields. `effect_uncertain` cannot be inferred from `unresolved_record_id`, because a failed journal lookup can omit that ID. `do_not_retry` is a core instruction, not an assertion that the model obeys it. No raw exception, argument, result, or journal ID is added to escalation text.

| Observed Runtime event | Framework representation | Target/replay evidence |
| --- | --- | --- |
| `SUCCEEDED`, value within cap | Return bounded value | Existing permit and journal path; no framework retry |
| `SUCCEEDED`, output withheld | Return redacted output-withheld result, not truncated value | Outcome remains confirmed |
| `REJECTED_INVALID`, `DENIED`, `FAILED_PRE_DISPATCH`, `APPROVAL_EXPIRED` | Neutral redacted state/result message | No adapter call for pre-dispatch states; any new call goes through Runtime |
| `AWAITING_APPROVAL` | `CallDeferred`; host stores pending correlation | No target call or permit; only DispatchGuard `resume` can dispatch |
| `UNKNOWN_AFTER_DISPATCH` or `CANCELLED_AFTER_DISPATCH` | Neutral structured result with `unknown=true` and core escalation text | Never `ToolFailed`/`ModelRetry`; effectful guard blocks new calls |
| `FAILED_REPORTED` with `effect_uncertain=true` | Neutral structured result retaining `FAILED_REPORTED` and uncertainty | Core guard blocks new effectful calls; MCP `isError` stays `FAILED_REPORTED` |
| `FAILED_REPORTED` with `effect_uncertain=false` | Redacted Pydantic `ToolFailed` | Still `FAILED_REPORTED`, never proof of no-effect solely from MCP `isError` |
| Runtime typed error before dispatch | Propagate typed/redacted host error or safe local result according to error code | Fail closed; never call target from error handler |
| Framework malformed JSON before toolset | Framework pre-call rejection | Zero target calls; documented parse boundary |

No MCP transport code or error-code table changes. The existing [MCP evidence table](../../../../docs/adapters/mcp.md) and 2026-07-28 code verification remain authoritative; the framework accepts only Runtime results, not raw SDK exceptions. Its own `ModelRetry`, auto timeout, or `tool_error_behavior='retry'` must never wrap a DispatchGuard target call.

### 4. Approval and cancellation

When Runtime returns `AWAITING_APPROVAL`, retain invocation ID, original arguments, and trusted context in host-owned pending state keyed to Pydantic's tool call ID. Raise `CallDeferred` to pause the run. The host authenticates an approver before `issue_approval`, and `resume` resubmits the original arguments and trusted context; Rust revalidates bindings, policy, guard, nonce, and durable dispatch. The host supplies the mapped completed result as `DeferredToolResults` on the follow-up run. A Pydantic `ToolApproved`, `answered_by`, client history, or override arguments do not bypass this path. After restart, old pending approvals cannot resume and require a new request.

Do not configure Pydantic per-tool timeout for guarded tools: [its documented behavior](https://ai.pydantic.dev/timeouts/) makes timeout a retry prompt. Runtime enforces absolute invocation deadlines and pre/post-dispatch cancellation classification. If the agent run cancels, the host receives cancellation, checks Runtime's durable/audit outcome, and does not assume the target stopped. The adapter does not schedule a new call from a cancelled result. A framework run limit may constrain model loops but is not the replay barrier.

### 5. FFI, dependencies, and evidence

The new Rust API supplies read-only registered definition data, strict-JSON validation, and core result metadata. PyO3 performs conversion and typed error mapping only. Large validation and any disk-touching registry lookup release the GIL; disk I/O is scheduled off the asyncio loop. Existing panic containment still fails closed before `DISPATCHING` and returns unknown afterward. No new unsafe or Python implementation of hashing, state, policy, or retry semantics is permitted. Exact Pydantic release(s), Python floor, hook ordering, license and transitive licenses must be checked before pinning a bounded optional `pydantic-ai-slim` dependency. PyPI currently lists [2.84.0 as MIT and Python ≥3.11](https://pypi.org/project/pydantic-ai-slim/); this is a planning observation, not a compatibility test.

## Risks / Trade-offs

- **Pydantic parses before the toolset or provides only dicts** → Use the raw validation hook where possible, reject invalid raw JSON before execution, and document provider-specific limits; no target call may occur from a framework pre-call rejection.
- **Other agent tools or capabilities bypass Runtime** → Reject unsupported executable registrations at guarded-agent setup and test a mixed-tool agent fails closed.
- **A model repeats a guarded call despite text** → Assert the new invocation is `DENIED` by the durable unresolved-action guard with zero target calls, including after restart and with reworded arguments.
- **Deferral or cancellation loses a framework return** → Keep pending correlation host-side, make `resume` the only approval dispatch path, and use journal/guard evidence rather than model history as recovery authority.
- **Framework or dependency update changes hook behavior** → Bound versions, run minimum/latest probe and full framework tests in the claimed wheel matrix before broad claims.

## Migration Plan

The integration is opt-in; existing callable and MCP Runtime APIs continue to work. Introduce additive fields and read-only APIs, then the optional toolset and host examples. A host that enables the guarded-agent check must remove direct executable tools from that agent or register them in DispatchGuard first. Rollback is removal of the optional integration; journal format and stored invocations do not change. Update status and evidence documents only after actual validation.

## Open Questions

No owner decision remains open. Implementation must verify the selected Pydantic release's public raw-argument hook, deferred result delivery, timeout behavior, and guarded-agent inspection surface. A failed hook probe blocks apply and requires design review; it is not permission to bypass core validation or guards.
