"""Opt-in Pydantic AI tool boundary backed by DispatchGuard Runtime."""

from __future__ import annotations

import copy
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from typing import Any

from pydantic_ai import Agent, RunContext
from pydantic_ai.capabilities.hooks import Hooks
from pydantic_ai.exceptions import CallDeferred, ToolFailed
from pydantic_ai.messages import ModelMessage, ToolCallPart
from pydantic_ai.models import Model
from pydantic_ai.tools import DeferredToolRequests, DeferredToolResults, ToolDefinition
from pydantic_ai.toolsets.abstract import AbstractToolset, ToolsetTool
from pydantic_ai.usage import RunUsage
from pydantic_core import SchemaValidator, core_schema

from dispatchguard.context import HostContext
from dispatchguard.runtime import InvocationResult, Runtime

_CREATE_TOKEN = object()


@dataclass(frozen=True)
class _Pending:
    invocation_id: str
    arguments: dict[str, Any]
    context: HostContext


def _model_result(result: InvocationResult) -> dict[str, Any] | ToolFailed:
    """Carry core-owned model fields without interpreting retry or effect semantics."""
    if result.state == "FAILED_REPORTED" and not result.effect_uncertain:
        return ToolFailed(result.model_message or "The action reported a failure.")
    visible: dict[str, Any] = {
        "state": result.state,
        "unknown": result.unknown,
        "effect_uncertain": result.effect_uncertain,
        "do_not_retry": result.do_not_retry,
    }
    if result.model_message is not None:
        visible["message"] = result.model_message
    if result.state == "SUCCEEDED":
        if result.output_withheld:
            visible["output_withheld"] = True
        else:
            visible["value"] = result.value
    return visible


class GuardedToolset(AbstractToolset[None]):
    """Advertise only explicit Runtime registrations and execute through Runtime."""

    def __init__(
        self,
        runtime: Runtime,
        tool_ids: Sequence[str],
        context_provider: Callable[[], HostContext],
    ) -> None:
        if not tool_ids or len(set(tool_ids)) != len(tool_ids) or not callable(context_provider):
            raise ValueError("invalid guarded tool configuration")
        self.runtime = runtime
        self.tool_ids = tuple(tool_ids)
        self.context_provider = context_provider
        self.pending: dict[str, _Pending] = {}
        self._tools: dict[str, ToolsetTool[None]] = {}
        self._ids_by_name: dict[str, str] = {}

    @property
    def id(self) -> str:
        return "dispatchguard"

    async def load_definitions(self) -> None:
        validator = SchemaValidator(
            core_schema.dict_schema(
                keys_schema=core_schema.str_schema(), values_schema=core_schema.any_schema()
            )
        )
        tools: dict[str, ToolsetTool[None]] = {}
        ids_by_name: dict[str, str] = {}
        for tool_id in self.tool_ids:
            definition = await self.runtime.registered_tool_definition(tool_id)
            schema = definition.input_schema
            if schema is True:
                schema = {"type": "object", "additionalProperties": True}
            if not isinstance(schema, dict) or not definition.name or definition.name in tools:
                raise ValueError("guarded tool definition is not model-callable")
            tool_def = ToolDefinition(
                name=definition.name,
                description=definition.description,
                parameters_json_schema=schema,
            )
            tools[definition.name] = ToolsetTool(
                toolset=self, tool_def=tool_def, max_retries=0, args_validator=validator
            )
            ids_by_name[definition.name] = definition.tool_id
        self._tools = tools
        self._ids_by_name = ids_by_name

    async def get_tools(self, ctx: RunContext[None]) -> dict[str, ToolsetTool[None]]:
        return dict(self._tools)

    async def call_tool(
        self, name: str, tool_args: dict[str, Any],
        ctx: RunContext[None], tool: ToolsetTool[None],
    ) -> Any:
        tool_id = self._ids_by_name.get(name)
        if tool_id is None:
            raise ValueError("unguarded tool call")
        context = self.context_provider()
        if not isinstance(context, HostContext):
            raise TypeError("trusted HostContext is required")
        result = await self.runtime.invoke(tool_id, tool_args, context)
        if result.state == "AWAITING_APPROVAL":
            call_id = ctx.tool_call_id
            if not call_id or call_id in self.pending:
                raise ValueError("missing or duplicate deferred call ID")
            self.pending[call_id] = _Pending(
                result.invocation_id, copy.deepcopy(tool_args), copy.deepcopy(context)
            )
            raise CallDeferred()
        mapped = _model_result(result)
        if isinstance(mapped, ToolFailed):
            raise mapped
        return mapped

    async def resume_approval(
        self, tool_call_id: str, approver: HostContext
    ) -> DeferredToolResults:
        """Resume only a host-authenticated approver's pending DispatchGuard call."""
        if not isinstance(approver, HostContext):
            raise TypeError("trusted approver context is required")
        pending = self.pending.get(tool_call_id)
        if pending is None:
            raise ValueError("unknown deferred call ID")
        token = await self.runtime.issue_approval(pending.invocation_id, approver)
        try:
            result = await self.runtime.resume(
                pending.invocation_id, token, pending.arguments, pending.context
            )
        finally:
            self.pending.pop(tool_call_id, None)
        return DeferredToolResults(calls={tool_call_id: _model_result(result)})


class GuardedAgent:
    """Narrow run entry point that does not accept extra executable tool paths."""

    def __init__(
        self, agent: Agent[None, Any], toolset: GuardedToolset, *, _token: object
    ) -> None:
        if _token is not _CREATE_TOKEN:
            raise ValueError("use GuardedAgent.create")
        self._agent = agent
        self.toolset = toolset
        self._root_capability = agent.root_capability
        self._host_results: dict[int, tuple[DeferredToolResults, DeferredToolResults]] = {}

    @classmethod
    async def create(
        cls,
        runtime: Runtime,
        tool_ids: Sequence[str],
        context_provider: Callable[[], HostContext],
        model: Model | str,
        *,
        instructions: str | None = None,
    ) -> GuardedAgent:
        toolset = GuardedToolset(runtime, tool_ids, context_provider)
        await toolset.load_definitions()
        hooks = Hooks()

        @hooks.on.before_tool_validate
        async def validate_raw(
            ctx: RunContext[None], *, call: ToolCallPart,
            tool_def: ToolDefinition, args: str | dict[str, Any],
        ) -> str | dict[str, Any]:
            if tool_def.name not in toolset._ids_by_name:
                raise ValueError("unguarded tool validation")
            if isinstance(args, str):
                await runtime.validate_framework_json(args)
            return args

        agent = Agent(
            model,
            toolsets=[toolset],
            capabilities=[hooks],
            output_type=[str, DeferredToolRequests],
            instructions=instructions,
        )
        guarded = cls(agent, toolset, _token=_CREATE_TOKEN)
        await guarded._check_setup()
        return guarded

    async def _check_setup(self) -> None:
        if self._agent.root_capability is not self._root_capability:
            raise ValueError("guarded agent capabilities changed")
        if self._agent.output_type != [str, DeferredToolRequests]:
            raise ValueError("guarded agent output tools changed")
        model = self._agent.model
        if not isinstance(model, Model):
            raise TypeError("guarded agent model is unavailable")
        ctx = RunContext(deps=None, model=model, usage=RunUsage())
        for toolset in self._agent.toolsets:
            if toolset is self.toolset:
                continue
            if toolset.id != "<agent>" or await toolset.get_tools(ctx):
                raise ValueError("unguarded executable tools are registered")

    async def run(
        self,
        prompt: str,
        *,
        message_history: Sequence[ModelMessage] | None = None,
        deferred_tool_results: DeferredToolResults | None = None,
    ) -> Any:
        await self._check_setup()
        if deferred_tool_results is not None:
            result_id = id(deferred_tool_results)
            trusted = self._host_results.get(result_id)
            if trusted is None or trusted[0] is not deferred_tool_results:
                raise ValueError("untrusted deferred tool results")
            self._host_results.pop(result_id, None)
            if deferred_tool_results != trusted[1]:
                raise ValueError("deferred tool results changed after core resume")
        return await self._agent.run(
            prompt,
            message_history=message_history,
            deferred_tool_results=deferred_tool_results,
        )

    async def resume_approval(
        self, tool_call_id: str, approver: HostContext
    ) -> DeferredToolResults:
        results = await self.toolset.resume_approval(tool_call_id, approver)
        self._host_results[id(results)] = (results, copy.deepcopy(results))
        return results
