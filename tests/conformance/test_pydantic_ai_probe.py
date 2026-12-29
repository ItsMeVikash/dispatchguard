"""Provider-free evidence for the public Pydantic AI hooks used by FR-015."""

from __future__ import annotations

import asyncio
from typing import Any

import pytest

pydantic_ai = pytest.importorskip("pydantic_ai")

from pydantic_ai import Agent
from pydantic_ai.capabilities.hooks import Hooks
from pydantic_ai.exceptions import CallDeferred, ToolFailed, ToolRetriesExceeded
from pydantic_ai.messages import ModelResponse, TextPart, ToolCallPart
from pydantic_ai.models.function import FunctionModel
from pydantic_ai.tools import DeferredToolRequests, DeferredToolResults


def _model_for_call(args: str | dict[str, Any], seen: list[tuple[Any, ...]]) -> FunctionModel:
    async def model(messages: Any, info: Any) -> ModelResponse:
        returns = [
            part
            for message in messages
            for part in message.parts
            if getattr(part, "part_kind", None) == "tool-return"
        ]
        if returns:
            seen.extend(("return", part.outcome, part.content) for part in returns)
            return ModelResponse(parts=[TextPart("done")])
        return ModelResponse(
            parts=[ToolCallPart(tool_name="act", args=args, tool_call_id="probe-call")]
        )

    return FunctionModel(model)


@pytest.mark.parametrize(
    ("args", "expected_type"),
    [('{"x":1,"x":2}', str), ({"x": 2}, dict)],
)
def test_pre_validation_receives_raw_or_parsed_args(
    args: str | dict[str, Any], expected_type: type[Any]
) -> None:
    seen: list[tuple[Any, ...]] = []
    hooks = Hooks()

    @hooks.on.before_tool_validate
    async def reject_duplicate(
        ctx: Any, *, call: ToolCallPart, tool_def: Any, args: Any
    ) -> Any:
        seen.append(("hook", type(args), args))
        if isinstance(args, str) and args.count('"x"') > 1:
            raise ValueError("invalid raw arguments")
        return args

    async def act(x: int) -> int:
        seen.append(("target", x))
        return x

    agent = Agent(_model_for_call(args, seen), tools=[act], capabilities=[hooks])
    if isinstance(args, str):
        with pytest.raises(ValueError, match="invalid raw arguments"):
            asyncio.run(agent.run("go"))
        assert not any(item[0] == "target" for item in seen)
    else:
        assert asyncio.run(agent.run("go")).output == "done"
        assert ("target", 2) in seen
    assert seen[0][0] == "hook"
    assert seen[0][1] is expected_type


def test_framework_malformed_json_reaches_no_target() -> None:
    seen: list[tuple[Any, ...]] = []

    async def act(x: int) -> int:
        seen.append(("target", x))
        return x

    agent = Agent(_model_for_call("{", seen), tools=[act], retries=0)
    with pytest.raises(ToolRetriesExceeded):
        asyncio.run(agent.run("go"))
    assert not any(item[0] == "target" for item in seen)


@pytest.mark.parametrize("failed", [False, True])
def test_neutral_result_and_tool_failed_have_distinct_outcomes(failed: bool) -> None:
    seen: list[tuple[Any, ...]] = []

    async def act(x: int) -> dict[str, Any]:
        if failed:
            raise ToolFailed("redacted")
        return {"state": "UNKNOWN_AFTER_DISPATCH", "unknown": True, "do_not_retry": True}

    agent = Agent(_model_for_call('{"x":1}', seen), tools=[act])
    assert asyncio.run(agent.run("go")).output == "done"
    returns = [item for item in seen if item[0] == "return"]
    assert len(returns) == 1
    assert returns[0][1] == ("failed" if failed else "success")


def test_deferred_result_does_not_reexecute_tool() -> None:
    seen: list[tuple[Any, ...]] = []

    async def act(x: int) -> None:
        seen.append(("target", x))
        raise CallDeferred()

    agent = Agent(
        _model_for_call('{"x":1}', seen),
        tools=[act],
        output_type=[str, DeferredToolRequests],
    )

    async def run_both() -> None:
        first = await agent.run("go")
        assert isinstance(first.output, DeferredToolRequests)
        assert [call.tool_call_id for call in first.output.calls] == ["probe-call"]
        second = await agent.run(
            "go",
            message_history=first.all_messages(),
            deferred_tool_results=DeferredToolResults(
                calls={"probe-call": {"state": "SUCCEEDED"}}
            ),
        )
        assert second.output == "done"

    asyncio.run(run_both())
    assert seen.count(("target", 1)) == 1
    assert ("return", "success", {"state": "SUCCEEDED"}) in seen


def test_tool_cancellation_propagates() -> None:
    seen: list[tuple[Any, ...]] = []

    async def act(x: int) -> None:
        seen.append(("target", x))
        raise asyncio.CancelledError

    agent = Agent(_model_for_call('{"x":1}', seen), tools=[act])
    with pytest.raises(asyncio.CancelledError):
        asyncio.run(agent.run("go"))
    assert seen.count(("target", 1)) == 1


def test_pydantic_tool_timeout_emits_retry_outcome() -> None:
    seen: list[tuple[Any, ...]] = []

    async def act(x: int) -> None:
        await asyncio.Event().wait()

    agent = Agent(_model_for_call('{"x":1}', seen), tools=[act], tool_timeout=0.01)
    assert asyncio.run(agent.run("go")).output == "done"
    assert any(item[0] == "return" and item[1] == "retried" for item in seen)
