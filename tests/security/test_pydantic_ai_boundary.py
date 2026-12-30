"""Guarded Pydantic setup and redacted model returns."""

from __future__ import annotations

import asyncio
import sqlite3
from pathlib import Path
from typing import Any

import pytest

pytest.importorskip("pydantic_ai")
from dispatchguard import HostContext, InvalidInvocationError, Runtime, ToolContract
from dispatchguard.integrations.pydantic_ai import GuardedAgent
from pydantic_ai.messages import ModelResponse, TextPart, ToolCallPart
from pydantic_ai.models.function import FunctionModel


async def _runtime(tmp_path: Path) -> Runtime:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    return await Runtime.open(tmp_path / "journal.sqlite", "key-1", key, set())


def _contract() -> ToolContract:
    return ToolContract(
        id="charge", name="Charge", source_type="PYTHON_CALLABLE",
        source_id="charge", contract_version="1", owner="tests",
        input_schema=True, effect="WRITE", failure_semantics="UNKNOWN",
    )


def test_direct_tool_added_to_guarded_agent_fails_setup(tmp_path: Path) -> None:
    async def scenario() -> None:
        runtime = await _runtime(tmp_path)
        calls = 0

        def target(amount: int) -> int:
            nonlocal calls
            calls += 1
            return amount

        runtime.register(_contract(), target, allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            return ModelResponse(parts=[ToolCallPart(tool_name="Charge", args={"amount": 1})])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant",
                                                     correlation_id="CANARY_CORRELATION_4481"),
            FunctionModel(model),
        )

        @guarded._agent.tool_plain
        def bypass() -> str:
            return "unguarded"

        with pytest.raises(ValueError, match="unguarded executable"):
            await guarded.run("go")
        assert calls == 0

    asyncio.run(scenario())


def test_ambiguous_result_excludes_argument_and_error_canaries(
    tmp_path: Path, caplog: Any
) -> None:
    async def scenario() -> None:
        runtime = await _runtime(tmp_path)
        canary = "CANARY_ARG_4481"
        observed: list[str] = []

        def target(amount: int, secret: str) -> int:
            raise ValueError("CANARY_ERROR_4481")

        runtime.register(_contract(), target, allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            returns = [
                part for message in messages for part in message.parts
                if getattr(part, "part_kind", None) == "tool-return"
            ]
            if returns:
                observed.append(str(returns[-1].content))
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(
                tool_name="Charge", args={"amount": 1, "secret": canary}
            )])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant",
                                                     correlation_id="CANARY_CORRELATION_4481"),
            FunctionModel(model),
        )
        assert (await guarded.run("go")).output == "done"
        assert len(observed) == 1
        assert "FAILED_REPORTED" in observed[0]
        assert "effect_uncertain" in observed[0]
        assert canary not in observed[0]
        assert "CANARY_ERROR_4481" not in observed[0]
        assert "CANARY_CORRELATION_4481" not in observed[0]
        for private_field in ("outcome_certainty", "evidence", "audit_event_id", "error"):
            assert private_field not in observed[0]
        connection = sqlite3.connect(tmp_path / "journal.sqlite")
        assert canary not in str(connection.execute("SELECT * FROM invocations").fetchall())
        audit = await runtime.drain_audit("tenant")
        assert canary not in str(audit)
        assert "CANARY_ERROR_4481" not in str(audit)
        assert canary not in caplog.text
        assert "CANARY_ERROR_4481" not in caplog.text

    asyncio.run(scenario())


def test_unregistered_or_colliding_definitions_fail_setup(tmp_path: Path) -> None:
    async def scenario() -> None:
        runtime = await _runtime(tmp_path)

        async def model(messages: Any, info: Any) -> ModelResponse:
            return ModelResponse(parts=[TextPart("done")])

        with pytest.raises(InvalidInvocationError):
            await GuardedAgent.create(
                runtime, ["missing"], lambda: HostContext("alice", "agent", "tenant"),
                FunctionModel(model),
            )
        runtime.register(_contract(), lambda amount: amount, allowed_principals={"alice"})
        runtime.register(ToolContract(
            id="other", name="Charge", source_type="PYTHON_CALLABLE",
            source_id="other", contract_version="1", owner="tests",
            input_schema=True,
        ), lambda amount: amount, allowed_principals={"alice"})
        with pytest.raises(ValueError, match="not model-callable"):
            await GuardedAgent.create(
                runtime, ["charge", "other"],
                lambda: HostContext("alice", "agent", "tenant"),
                FunctionModel(model),
            )

    asyncio.run(scenario())
