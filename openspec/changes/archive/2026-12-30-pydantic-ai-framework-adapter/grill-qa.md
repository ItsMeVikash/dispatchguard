# Locked decisions — FR-015 Pydantic AI adapter

These answers govern later proposal, design, specifications, and tasks. No implementation is authorized. Scope is FR-015 and its FR-007 framework replay boundary; the PRD remains frozen.

## Q1. Framework choice

**Decision:** Choose Pydantic AI. Its custom toolset has async `get_tools` and `call_tool` hooks, and its deferred-tool flow can pause a run. Do not use its `ToolFailed` carrier for an unknown outcome: that carrier records `outcome='failed'`. Return a neutral structured result instead. The alternative OpenAI Agents SDK has an async custom `FunctionTool` hook, but no clearer unknown carrier for this slice. [Pydantic toolset docs](https://ai.pydantic.dev/toolsets/), [Pydantic failure docs](https://ai.pydantic.dev/tools-toolsets/tools-advanced/), [OpenAI Agents tool docs](https://openai.github.io/openai-agents-python/tools/).

## Q2. Outcome mapping

**Decision:** `UNKNOWN_AFTER_DISPATCH` and post-dispatch cancellation stay neutral structured results with `unknown=true`. `FAILED_REPORTED` with core-classified uncertain effect stays a neutral structured result, preserving `state=FAILED_REPORTED` and an explicit effect-uncertain indicator; it is never presented as confirmed no-effect. Only `FAILED_REPORTED` with core-classified `effect_uncertain=false` may use Pydantic `ToolFailed`, with redacted text. The adapter never raises `ModelRetry` for an ambiguous outcome and never retries a runtime result. MCP `isError` remains `FAILED_REPORTED` regardless of this framework representation and is never classified as proven no-effect.

## Q3. Result metadata

**Decision:** Add minimal, additive, core-owned `effect_uncertain`, `do_not_retry`, and `model_message` fields through Rust, PyO3, and public `InvocationResult`. The adapter must not infer uncertainty from `unresolved_record_id`, which can be absent during journal degradation, or reimplement state and retry policy in Python. These fields are specifically needed for FR-015 mapping.

## Q4. Approval

**Decision:** For `AWAITING_APPROVAL`, use Pydantic's `CallDeferred` flow and keep the DispatchGuard invocation ID and original arguments in trusted host state. The host authenticates an approver, calls `Runtime.issue_approval`, then `Runtime.resume` with the original arguments and trusted context; it supplies only the mapped result on the follow-up Pydantic run. Pydantic approval flags, client-supplied deferred answers, and `answered_by` are not authorization. Pending DispatchGuard approvals do not survive a process restart. [Pydantic deferred tools](https://ai.pydantic.dev/deferred-tools/).

## Q5. Cancellation and deadlines

**Decision:** Guarded tools use Runtime deadlines and no Pydantic per-tool timeout, because its timeout becomes model retry feedback. Agent-run cancellation propagates to the host. DispatchGuard's durable outcome and unresolved guard remain authoritative; the host inspects them before another run. Local cancellation does not stop a remote effect. [Pydantic timeout behavior](https://ai.pydantic.dev/timeouts/).

## Q6. Trusted identity

**Decision:** Require a trusted host callback to supply `HostContext` per run or tool call. Reject missing context. Principal, agent, tenant, intent, session, approver, and policy authority cannot come from model arguments, tool metadata, or client-supplied deferred data.

## Q7. Model-safe escalation

**Decision:** Use fixed, short, redacted, core-owned escalation text for ambiguous or guard-blocked calls, for example: “This action may have occurred. Do not try it again. Ask a human operator to verify and resolve it.” The structured model result carries state, `unknown` or `effect_uncertain`, and `do_not_retry`. It excludes raw arguments/results, tenant, approval details, journal IDs, and raw error text.

## Q8. Guarded registration

**Decision:** Provide an adapter-owned Pydantic toolset built from an explicit allowlist of DispatchGuard tool IDs. A guarded-agent setup check rejects other executable toolsets or direct function tools in that agent. This protects the claim that every executable tool call in the guarded agent reaches DispatchGuard. Output tools and other framework features must be reviewed for bypasses before the claim is made.

## Q9. Framework parse boundary

**Decision:** The guarantee covers every executable, parsed tool call. Pydantic may reject malformed model JSON before `call_tool`; that path must be tested for zero target calls and documented as a framework pre-call limit. DispatchGuard remains responsible for final validation, authorization, journaling, permit, execution state, and replay protection for every call that could dispatch.

## Q10. Tool definitions

**Decision:** Add a read-only Runtime API exposing the trusted, already registered tool ID, name, description, and input schema. The adapter's explicit allowlist selects from that source, including reviewed MCP tools, so the host does not maintain duplicate model-facing schemas. Registration and contract review still occur through existing host-controlled APIs; the read-only API grants no dispatch authority.

## Q11. Raw model JSON

**Decision:** Add a narrow Rust-backed raw-JSON validation hook before Pydantic converts model tool arguments to a dict when the framework supplies raw JSON. Duplicate keys, unsafe integers, and other invalid JSON must not be silently normalized into an executable call. Some providers expose only already parsed arguments; document that original bytes cannot be verified there, and retain ordinary core validation and permit gating for every call that could dispatch. Verify the actual hook and payload behavior against the selected Pydantic release before implementation. [Pydantic validation hooks](https://ai.pydantic.dev/hooks/).
