# Pydantic AI guarded toolset (FR-015)

The host-facing `InvocationResult` now includes core-owned certainty, evidence, redacted error, and a constructed audit event ID; see the [public result contract](../public-result-contract.md). The model-facing tool result still contains only its fixed bounded state, uncertainty, no-retry flag, safe message, and permitted value. The correlation ID stays in trusted host policy context and never becomes a model field.

This opt-in adapter wraps a Pydantic AI agent with an explicit allowlist of registered DispatchGuard tool IDs. The host owns registration, trusted identity, approver authentication, model selection, and any UI. The wrapper accepts no direct Pydantic function tools, extra executable toolsets, executable output functions, run-level capabilities, or Pydantic per-tool timeout. The [three-platform wheel run for `67b722b`](https://github.com/ItsMeVikash/dispatchguard/actions/runs/52580835597) passed the optional framework suite and feature-gated panic wheel on Linux, macOS arm64, and Windows. External integration gates remain unevaluated.

## Install and create a guarded agent

Install this package with `pip install 'dispatchguard[pydantic-ai]'` in a Python 3.11+ environment. The optional extra pins the tested `pydantic-ai-slim==2.84.0` release. Supply your own model provider package and credentials according to Pydantic AI's provider documentation. Importing `dispatchguard` alone does not require Pydantic AI.

```python
from pathlib import Path

from dispatchguard import HostContext, Runtime, ToolContract
from dispatchguard.integrations.pydantic_ai import GuardedAgent

async def build_agent(model, authenticated_session):
    runtime = await Runtime.open(
        Path("journal.sqlite"), "key-1", Path("host-key.bin"), {"ops"}
    )
    runtime.register(
        ToolContract(
            id="charge", name="charge", source_type="PYTHON_CALLABLE",
            source_id="charge:v1", contract_version="1", owner="host",
            input_schema={"type": "object", "properties": {
                "amount": {"type": "integer"}}},
            effect="WRITE", failure_semantics="UNKNOWN",
        ),
        charge_target,
        allowed_principals={"alice"},
    )
    return await GuardedAgent.create(
        runtime,
        ["charge"],
        lambda: HostContext(
            authenticated_session.principal_id,
            "billing-agent",
            authenticated_session.tenant_id,
        ),
        model,
    )
```

`charge_target` is a host-owned callable. The host must create and protect the HMAC key file before opening Runtime. For an MCP tool, first use `await runtime.register_mcp_server(config)`, inspect its observed pin, and approve the exact reviewed definition through `await runtime.review(...)`; then place the registered ID, such as `server/probe`, in the `GuardedAgent.create` allowlist. The toolset reads the registered name, description, and schema from Rust. Runtime still refreshes MCP definitions and applies drift policy at invocation. Tool metadata and descriptions are untrusted data and never grant authorization.

```python
tool_ids = await runtime.register_mcp_server(trusted_mcp_config)
pin = runtime.observed_mcp_pin(tool_ids[0])
assert pin is not None
await runtime.review(tool_ids[0], authenticated_reviewer, None, pin)
guarded_mcp = await GuardedAgent.create(
    runtime, tool_ids, trusted_context_callback, model
)
```

`trusted_mcp_config`, `authenticated_reviewer`, and `trusted_context_callback` are host-owned values; see the [MCP adapter guide](mcp.md) for their setup and drift limits.

The `context_provider` callback must read authenticated host state. It is called on each executable tool call; model arguments, framework metadata, and client-supplied history cannot set principal, agent, or tenant authority. An unregistered ID, duplicate name, or unsupported definition fails guarded setup. A boolean `true` input schema is advertised as a permissive object because Pydantic tool calls carry JSON objects; Runtime still validates the actual registered schema. A boolean `false` schema cannot be exposed as an executable tool.

## Approval and continuation

If policy requires approval, `await guarded.run(prompt)` yields `DeferredToolRequests` and no target call. Keep that result and its history in trusted host state. After authenticating the approver, use the original tool call ID:

```python
from pydantic_ai.tools import DeferredToolRequests

first = await guarded.run("Charge the account")
if isinstance(first.output, DeferredToolRequests):
    call_id = first.output.calls[0].tool_call_id
    # authenticated_approver is created by the host after authentication.
    deferred = await guarded.resume_approval(call_id, authenticated_approver)
    final = await guarded.run(
        "Continue", message_history=first.all_messages(),
        deferred_tool_results=deferred,
    )
```

`resume_approval` calls `Runtime.issue_approval` and `Runtime.resume` with the stored original arguments and trusted context. DispatchGuard checks the bound, single-use token and current policy before dispatch. The wrapper accepts only the deferred result object produced by its own successful core resume, once. Pydantic approval flags, `answered_by`, changed arguments, and client-provided `DeferredToolResults` have no authorization role. Pending approval correlation is in host process memory; after restart, request approval again. The host must authenticate approvers upstream and keep original history and pending data away from untrusted clients.

## Outcome and transport evidence

| Runtime observation | Pydantic representation | Target and replay boundary |
| --- | --- | --- |
| `SUCCEEDED` | Neutral structured result with bounded value, or `output_withheld=true` | Runtime permit and target path completed; no framework retry |
| `REJECTED_INVALID`, `DENIED`, `FAILED_PRE_DISPATCH`, `APPROVAL_EXPIRED` | Redacted structured result | No target call for the rejected invocation |
| `AWAITING_APPROVAL` | `CallDeferred` | No target call; host must use core resume |
| `UNKNOWN_AFTER_DISPATCH` or `CANCELLED_AFTER_DISPATCH` | Neutral structured result with `unknown=true` | Core guard blocks new matching effectful calls |
| `FAILED_REPORTED` with `effect_uncertain=true` | Neutral structured result retaining its state | Core guard blocks new matching effectful calls |
| `FAILED_REPORTED` with `effect_uncertain=false` | Redacted `ToolFailed` | No statement about MCP `isError` proving no effect |
| Framework syntax rejection before the tool hook | Framework error | Zero target calls; no claim of core validation |

The core supplies `effect_uncertain`, `do_not_retry`, and fixed redacted `model_message`. The escalation text tells the model to stop and ask an operator to verify and resolve the action. These fields do not depend on an unresolved-record ID being available. The model may still request another call; the durable guard, keyed by tenant, tool, and scope, is the replay barrier. An authenticated host resolves a record through `Runtime.resolve()` only after reconciling the external effect. Do not treat the framework's successful return carrier for an ambiguous result as a confirmed target success.

For raw JSON tool arguments, a public Pydantic pre-validation hook calls Rust strict JSON validation before Pydantic can collapse duplicate keys or unsafe numbers. Some providers supply only a parsed dict; original bytes cannot be checked then, but every executable parsed call still enters Runtime schema, policy, journal, and permit checks. Framework-rejected malformed syntax does not reach Runtime and must reach no target.

Runtime deadlines govern guarded tools. Pydantic per-tool timeout produces `outcome='retried'` feedback and is therefore excluded from this wrapper. Agent-run cancellation propagates to the host; a local cancellation does not stop a possible downstream effect. Before starting another run, inspect the durable unresolved-action and audit evidence and reconcile any unknown effect. The wrapper does not authorize a new call merely because a model asks again or because a framework run ended.

This adapter uses the existing callable and [MCP](mcp.md) execution paths. It adds no transport error-code classification, remote rollback, multi-replica deduplication, or release claim. The [verification record](../verification-pydantic-ai.md) identifies current test evidence and gaps.

The release-packaging change configures the same pinned `pydantic-ai-slim==2.84.0` suite in normal CPython 3.11–3.15 wheel cells on three OS targets. Those new cells have not yet produced green current-commit evidence; Python 3.12–3.15 compatibility is not claimed from the workflow definition. Any dependency update requires the existing hook, security, fault, and conformance probes with unchanged adapter source, as described in the [release procedure](../release-candidates.md).
