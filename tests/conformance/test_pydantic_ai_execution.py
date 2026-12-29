"""Provider-free guarded Pydantic calls and model replay resistance."""

from __future__ import annotations

import asyncio
import sqlite3
from contextlib import asynccontextmanager
from dataclasses import replace
from pathlib import Path
from types import SimpleNamespace
from typing import Any, Literal

import pytest

pytest.importorskip("pydantic_ai")
from dispatchguard import HostContext, InvalidInvocationError, Runtime, ToolContract
from dispatchguard.context import McpServerConfig, McpToolPolicy
from dispatchguard.integrations.pydantic_ai import GuardedAgent
from pydantic_ai.messages import ModelResponse, TextPart, ToolCallPart
from pydantic_ai.models.function import FunctionModel


async def _runtime(tmp_path: Path) -> Runtime:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    return await Runtime.open(tmp_path / "journal.sqlite", "key-1", key, {"ops"})


def _contract() -> ToolContract:
    return ToolContract(
        id="charge", name="Charge", source_type="PYTHON_CALLABLE",
        source_id="charge", contract_version="1", owner="tests",
        input_schema={"type": "object", "properties": {"amount": {"type": "integer"}},
                      "required": ["amount"]},
        effect="WRITE", failure_semantics="UNKNOWN",
    )


def _returns(messages: Any) -> list[Any]:
    return [
        part for message in messages for part in message.parts
        if getattr(part, "part_kind", None) == "tool-return"
    ]


@pytest.mark.parametrize("effect", ["WRITE", "UNKNOWN"])
def test_unknown_model_replay_stays_guarded(
    tmp_path: Path, effect: Literal["WRITE", "UNKNOWN"]
) -> None:
    async def scenario() -> None:
        runtime = await _runtime(tmp_path)
        calls = 0
        seen: list[Any] = []

        def target(amount: int) -> object:
            nonlocal calls
            calls += 1
            return (value for value in [amount])

        runtime.register(replace(_contract(), effect=effect), target,
                         allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            returns = _returns(messages)
            if len(returns) >= 2:
                seen.extend(returns)
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(
                tool_name="Charge", args={"amount": len(returns) + 1}
            )])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        assert (await guarded.run("go")).output == "done"
        assert calls == 1
        assert seen[0].content["state"] == "UNKNOWN_AFTER_DISPATCH"
        assert seen[0].content["unknown"] is True
        assert seen[0].content["effect_uncertain"] is True
        assert seen[0].content["do_not_retry"] is True
        assert seen[1].content["state"] == "DENIED"
        assert seen[1].content["do_not_retry"] is True

    asyncio.run(scenario())


@pytest.mark.parametrize("args", ['{"amount":1,"amount":2}', '{"amount":9007199254740992}'])
def test_raw_argument_guard_precedes_target(tmp_path: Path, args: str) -> None:
    async def scenario() -> None:
        runtime = await _runtime(tmp_path)
        calls = 0

        def target(amount: int) -> int:
            nonlocal calls
            calls += 1
            return amount

        runtime.register(_contract(), target, allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            return ModelResponse(parts=[ToolCallPart(tool_name="Charge", args=args)])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        with pytest.raises(InvalidInvocationError):
            await guarded.run("go")
        assert calls == 0

    asyncio.run(scenario())


def test_denied_identity_never_reaches_target(tmp_path: Path) -> None:
    async def scenario() -> None:
        runtime = await _runtime(tmp_path)
        calls = 0

        def target(amount: int) -> int:
            nonlocal calls
            calls += 1
            return amount

        runtime.register(_contract(), target, allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            returns = _returns(messages)
            if returns:
                assert returns[0].content["state"] == "DENIED"
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(
                tool_name="Charge", args={"amount": 1, "principal_id": "alice"}
            )])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("bob", "agent", "tenant"),
            FunctionModel(model),
        )
        assert (await guarded.run("go")).output == "done"
        assert calls == 0

    asyncio.run(scenario())


def test_missing_trusted_identity_fails_before_runtime_call(tmp_path: Path) -> None:
    async def scenario() -> None:
        runtime = await _runtime(tmp_path)
        calls = 0

        def target(amount: int) -> int:
            nonlocal calls
            calls += 1
            return amount

        runtime.register(_contract(), target, allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            return ModelResponse(parts=[ToolCallPart(
                tool_name="Charge", args={"amount": 1}
            )])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: None, FunctionModel(model)  # type: ignore[arg-type]
        )
        with pytest.raises(TypeError, match="trusted HostContext"):
            await guarded.run("go")
        assert calls == 0

    asyncio.run(scenario())


def test_atomic_reported_failure_uses_tool_failed(tmp_path: Path) -> None:
    async def scenario() -> None:
        runtime = await _runtime(tmp_path)

        def target(amount: int) -> None:
            raise ValueError("CANARY_ERROR_279")

        runtime.register(
            replace(_contract(), failure_semantics="ATOMIC"),
            target, allowed_principals={"alice"},
        )

        async def model(messages: Any, info: Any) -> ModelResponse:
            returns = _returns(messages)
            if returns:
                assert returns[-1].outcome == "failed"
                assert returns[-1].content == "The action reported a failure."
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(
                tool_name="Charge", args={"amount": 1}
            )])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        assert (await guarded.run("go")).output == "done"

    asyncio.run(scenario())


def test_success_output_withheld_stays_success(tmp_path: Path) -> None:
    async def scenario() -> None:
        runtime = await _runtime(tmp_path)
        runtime.register(
            _contract(), lambda amount: "CANARY_OUTPUT_379" * 100_000,
            allowed_principals={"alice"},
        )

        async def model(messages: Any, info: Any) -> ModelResponse:
            returns = _returns(messages)
            if returns:
                content = returns[-1].content
                assert content["state"] == "SUCCEEDED"
                assert content["output_withheld"] is True
                assert "CANARY_OUTPUT_379" not in str(content)
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(
                tool_name="Charge", args={"amount": 1}
            )])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        assert (await guarded.run("go")).output == "done"

    asyncio.run(scenario())


def test_guard_survives_new_runtime_and_framework_run(tmp_path: Path) -> None:
    async def scenario() -> None:
        first_runtime = await _runtime(tmp_path)
        calls = 0

        def target(amount: int) -> object:
            nonlocal calls
            calls += 1
            return (value for value in [amount])

        first_runtime.register(_contract(), target, allowed_principals={"alice"})
        context = HostContext("alice", "agent", "tenant")
        first = await first_runtime.invoke("charge", {"amount": 1}, context)
        assert first.state == "UNKNOWN_AFTER_DISPATCH"
        second_runtime = await Runtime.open(
            tmp_path / "journal.sqlite", "key-1", tmp_path / "key", {"ops"}
        )
        second_runtime.register(_contract(), target, allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            returns = _returns(messages)
            if returns:
                assert returns[-1].content["state"] == "DENIED"
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(
                tool_name="Charge", args={"amount": 2}
            )])

        guarded = await GuardedAgent.create(
            second_runtime, ["charge"], lambda: context, FunctionModel(model)
        )
        assert (await guarded.run("go")).output == "done"
        assert calls == 1

    asyncio.run(scenario())


@pytest.mark.parametrize("is_error", [False, True])
def test_reviewed_mcp_tool_maps_through_guarded_agent(
    tmp_path: Path, monkeypatch: Any, is_error: bool
) -> None:
    from dispatchguard.adapters import mcp

    class Tool:
        name = "probe"

        def model_dump(self, **_kwargs: Any) -> dict[str, Any]:
            return {"name": "probe", "inputSchema": {"type": "object"}}

    class Client:
        protocol_version = "2026-07-28"

        @property
        def session(self) -> Client:
            return self

        async def list_tools(self, **_kwargs: Any) -> Any:
            return SimpleNamespace(tools=[Tool()])

        async def call_tool(self, _name: str, _arguments: dict[str, Any],
                            **_kwargs: Any) -> Any:
            return SimpleNamespace(
                result_type="complete", is_error=is_error,
                model_dump=lambda **_options: {"content": [{"type": "text", "text": "ok"}]},
            )

    @asynccontextmanager
    async def fake_client(*_args: Any, **_kwargs: Any) -> Any:
        yield Client(), SimpleNamespace(
            blocked_reason=None, permit_armed=False, delivery_header=None,
            tool_request_seen=False,
        )

    monkeypatch.setattr(mcp, "sdk_client", fake_client)

    async def scenario() -> None:
        runtime = await _runtime(tmp_path)
        config = McpServerConfig(
            "server", "tenant", "https://server.example/mcp", "target-v1",
            frozenset({"alice"}), frozenset({"reviewer"}), dict,
        )
        assert await runtime.register_mcp_server(config) == ("server/probe",)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review(
            "server/probe", HostContext("reviewer", "host", "tenant"), None, pin
        )

        async def model(messages: Any, info: Any) -> ModelResponse:
            returns = _returns(messages)
            if returns:
                assert returns[-1].content["state"] == (
                    "FAILED_REPORTED" if is_error else "SUCCEEDED"
                )
                if is_error:
                    assert returns[-1].outcome == "success"
                    assert returns[-1].content["effect_uncertain"] is True
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(tool_name="probe", args={})])

        guarded = await GuardedAgent.create(
            runtime, ["server/probe"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        assert (await guarded.run("go")).output == "done"

    asyncio.run(scenario())


def test_callable_observes_durable_dispatch_before_target(tmp_path: Path) -> None:
    async def scenario() -> None:
        runtime = await _runtime(tmp_path)
        states: list[str] = []

        def target(amount: int) -> int:
            row = sqlite3.connect(tmp_path / "journal.sqlite").execute(
                "SELECT state FROM invocations ORDER BY rowid DESC LIMIT 1"
            ).fetchone()
            assert row is not None
            states.append(row[0])
            return amount

        runtime.register(_contract(), target, allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            if _returns(messages):
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(
                tool_name="Charge", args={"amount": 1}
            )])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        assert (await guarded.run("go")).output == "done"
        assert states == ["DISPATCHING"]

    asyncio.run(scenario())


def test_tenant_isolation_and_authenticated_resolution_through_agent(
    tmp_path: Path,
) -> None:
    async def scenario() -> None:
        runtime = await _runtime(tmp_path)
        calls = 0

        def target(amount: int) -> object:
            nonlocal calls
            calls += 1
            if amount == 1:
                return (value for value in [amount])
            return amount

        runtime.register(_contract(), target, allowed_principals={"alice"})
        first = await runtime.invoke(
            "charge", {"amount": 1}, HostContext("alice", "agent", "tenant-a")
        )
        assert first.state == "UNKNOWN_AFTER_DISPATCH"
        assert first.unresolved_record_id is not None

        async def run_for(tenant: str, expected: str) -> None:
            async def model(messages: Any, info: Any) -> ModelResponse:
                returns = _returns(messages)
                if returns:
                    assert returns[-1].content["state"] == expected
                    return ModelResponse(parts=[TextPart("done")])
                return ModelResponse(parts=[ToolCallPart(
                    tool_name="Charge", args={"amount": 2}
                )])

            guarded = await GuardedAgent.create(
                runtime, ["charge"], lambda: HostContext("alice", "agent", tenant),
                FunctionModel(model),
            )
            assert (await guarded.run("go")).output == "done"

        await run_for("tenant-a", "DENIED")
        assert calls == 1
        await run_for("tenant-b", "SUCCEEDED")
        assert calls == 2
        await runtime.resolve(
            first.unresolved_record_id, "APPLIED", HostContext("ops", "host", "tenant-a")
        )
        await run_for("tenant-a", "SUCCEEDED")
        assert calls == 3

    asyncio.run(scenario())


def test_mcp_definition_drift_after_guarded_exposure(
    tmp_path: Path, monkeypatch: Any
) -> None:
    from dispatchguard.adapters import mcp

    description = ["original"]
    calls = 0

    class Tool:
        name = "probe"

        def model_dump(self, **_kwargs: Any) -> dict[str, Any]:
            return {"name": "probe", "description": description[0],
                    "inputSchema": {"type": "object"}}

    class Client:
        protocol_version = "2026-07-28"

        @property
        def session(self) -> Client:
            return self

        async def list_tools(self, **_kwargs: Any) -> Any:
            return SimpleNamespace(tools=[Tool()])

        async def call_tool(self, _name: str, _arguments: dict[str, Any],
                            **_kwargs: Any) -> Any:
            nonlocal calls
            calls += 1
            return SimpleNamespace(result_type="complete", is_error=False,
                                   model_dump=lambda **_options: {"content": []})

    @asynccontextmanager
    async def fake_client(*_args: Any, **_kwargs: Any) -> Any:
        yield Client(), SimpleNamespace(
            blocked_reason=None, permit_armed=False, delivery_header=None,
            tool_request_seen=False,
        )

    monkeypatch.setattr(mcp, "sdk_client", fake_client)

    async def scenario() -> None:
        runtime = await _runtime(tmp_path)
        config = McpServerConfig(
            "server", "tenant", "https://server.example/mcp", "target-v1",
            frozenset({"alice"}), frozenset({"reviewer"}), dict,
            semantic_drift_policy="REQUIRE_REVIEW",
            tool_policies={"probe": McpToolPolicy(effect="WRITE")},
        )
        await runtime.register_mcp_server(config)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review(
            "server/probe", HostContext("reviewer", "host", "tenant"), None, pin
        )

        async def model(messages: Any, info: Any) -> ModelResponse:
            returns = _returns(messages)
            if returns:
                assert returns[-1].content["state"] == "DENIED"
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(tool_name="probe", args={})])

        guarded = await GuardedAgent.create(
            runtime, ["server/probe"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        description[0] = "changed"
        runtime._mcp_servers["server"].cached_until = 0
        assert (await guarded.run("go")).output == "done"
        assert calls == 0

    asyncio.run(scenario())


def test_runtime_deadline_after_mcp_dispatch_is_neutral_in_guarded_agent(
    tmp_path: Path, monkeypatch: Any
) -> None:
    from dispatchguard.adapters import mcp

    release = asyncio.Event()

    class Tool:
        name = "probe"

        def model_dump(self, **_kwargs: Any) -> dict[str, Any]:
            return {"name": "probe", "inputSchema": {"type": "object"}}

    class Client:
        protocol_version = "2026-07-28"

        @property
        def session(self) -> Client:
            return self

        async def list_tools(self, **_kwargs: Any) -> Any:
            return SimpleNamespace(tools=[Tool()])

        async def call_tool(self, _name: str, _arguments: dict[str, Any],
                            **_kwargs: Any) -> Any:
            await release.wait()
            return SimpleNamespace(result_type="complete", is_error=False,
                                   model_dump=lambda **_options: {"content": []})

    @asynccontextmanager
    async def fake_client(*_args: Any, **_kwargs: Any) -> Any:
        yield Client(), SimpleNamespace(
            blocked_reason=None, permit_armed=False, delivery_header=None,
            tool_request_seen=False,
        )

    monkeypatch.setattr(mcp, "sdk_client", fake_client)

    async def scenario() -> None:
        key = tmp_path / "key"
        key.write_bytes(b"K" * 32)
        key.chmod(0o600)
        runtime = await Runtime.open(tmp_path / "journal.sqlite", "key-1", key, {"ops"},
                                     default_timeout_ms=100)
        config = McpServerConfig(
            "server", "tenant", "https://server.example/mcp", "target-v1",
            frozenset({"alice"}), frozenset({"reviewer"}), dict,
            tool_policies={"probe": McpToolPolicy(effect="WRITE")},
        )
        await runtime.register_mcp_server(config)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review(
            "server/probe", HostContext("reviewer", "host", "tenant"), None, pin
        )

        async def model(messages: Any, info: Any) -> ModelResponse:
            returns = _returns(messages)
            if returns:
                assert len(returns) == 1
                assert returns[0].outcome == "success"
                assert returns[0].content["state"] == "UNKNOWN_AFTER_DISPATCH"
                assert returns[0].content["unknown"] is True
                assert returns[0].content["do_not_retry"] is True
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(tool_name="probe", args={})])

        guarded = await GuardedAgent.create(
            runtime, ["server/probe"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        try:
            assert (await guarded.run("go")).output == "done"
        finally:
            release.set()

    asyncio.run(scenario())
