"""Deferred framework runs retain DispatchGuard approval authority."""

from __future__ import annotations

import asyncio
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import Any

import pytest

pytest.importorskip("pydantic_ai")
from dispatchguard import (
    DispatchDeniedError,
    HostContext,
    Runtime,
    ToolContract,
    _native,
)
from dispatchguard.integrations.pydantic_ai import GuardedAgent
from pydantic_ai.messages import ModelResponse, TextPart, ToolCallPart
from pydantic_ai.models.function import FunctionModel
from pydantic_ai.tools import DeferredToolRequests, DeferredToolResults, ToolApproved


def test_deferred_approval_requires_core_resume(tmp_path: Path) -> None:
    async def scenario() -> None:
        key = tmp_path / "key"
        key.write_bytes(b"K" * 32)
        key.chmod(0o600)
        runtime = await Runtime.open(tmp_path / "journal.sqlite", "key-1", key, set())
        calls = 0

        def target(amount: int) -> int:
            nonlocal calls
            calls += 1
            return amount + 1

        runtime.register(
            ToolContract(
                id="charge", name="Charge", source_type="PYTHON_CALLABLE",
                source_id="charge", contract_version="1", owner="tests",
                input_schema={"type": "object", "properties": {"amount": {"type": "integer"}}},
                effect="WRITE",
            ),
            target,
            allowed_principals={"alice"},
            policy=lambda *_: "REQUIRE_APPROVAL",
            policy_version="approval-v1",
            allowed_approvers={"tenant": {"ops"}},
        )

        async def model(messages: Any, info: Any) -> ModelResponse:
            returns = [
                part for message in messages for part in message.parts
                if getattr(part, "part_kind", None) == "tool-return"
            ]
            if returns:
                assert returns[-1].content["state"] == "SUCCEEDED"
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(
                tool_name="Charge", args={"amount": 1}, tool_call_id="approval-call"
            )])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        first = await guarded.run("go")
        assert isinstance(first.output, DeferredToolRequests)
        assert calls == 0
        fake = DeferredToolResults(calls={"approval-call": {"state": "SUCCEEDED"}})
        with pytest.raises(ValueError, match="untrusted deferred"):
            await guarded.run("go", message_history=first.all_messages(),
                              deferred_tool_results=fake)
        assert calls == 0
        changed_args = DeferredToolResults(approvals={
            "approval-call": ToolApproved(override_args={"amount": 2})
        })
        with pytest.raises(ValueError, match="untrusted deferred"):
            await guarded.run("go", message_history=first.all_messages(),
                              deferred_tool_results=changed_args)
        assert calls == 0

        with pytest.raises(DispatchDeniedError):
            await guarded.resume_approval(
                "approval-call", HostContext("mallory", "agent", "tenant")
            )
        assert calls == 0
        with pytest.raises(DispatchDeniedError):
            await guarded.resume_approval(
                "approval-call", HostContext("ops", "agent", "other-tenant")
            )
        assert calls == 0
        restarted = await Runtime.open(
            tmp_path / "journal.sqlite", "key-1", key, set()
        )
        restarted.register(
            ToolContract(
                id="charge", name="Charge", source_type="PYTHON_CALLABLE",
                source_id="charge", contract_version="1", owner="tests",
                input_schema={"type": "object", "properties": {"amount": {"type": "integer"}}},
                effect="WRITE",
            ), target, allowed_principals={"alice"},
            policy=lambda *_: "REQUIRE_APPROVAL", policy_version="approval-v1",
            allowed_approvers={"tenant": {"ops"}},
        )
        restarted_guarded = await GuardedAgent.create(
            restarted, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        with pytest.raises(ValueError, match="unknown deferred"):
            await restarted_guarded.resume_approval(
                "approval-call", HostContext("ops", "agent", "tenant")
            )
        assert calls == 0
        result = await guarded.resume_approval(
            "approval-call", HostContext("ops", "agent", "tenant")
        )
        assert calls == 1
        second = await guarded.run(
            "go", message_history=first.all_messages(), deferred_tool_results=result
        )
        assert second.output == "done"
        assert calls == 1
        with pytest.raises(ValueError, match="unknown deferred"):
            await guarded.resume_approval(
                "approval-call", HostContext("ops", "agent", "tenant")
            )
        with pytest.raises(ValueError, match="untrusted deferred"):
            await guarded.run(
                "go", message_history=first.all_messages(), deferred_tool_results=result
            )

    asyncio.run(scenario())


def test_agent_cancellation_after_dispatch_propagates_and_blocks_replay(
    tmp_path: Path,
) -> None:
    async def scenario() -> None:
        key = tmp_path / "key"
        key.write_bytes(b"K" * 32)
        key.chmod(0o600)
        runtime = await Runtime.open(tmp_path / "journal.sqlite", "key-1", key, set())
        entered = asyncio.Event()
        calls = 0

        async def target(amount: int) -> None:
            nonlocal calls
            calls += 1
            entered.set()
            await asyncio.Event().wait()

        contract = ToolContract(
            id="charge", name="Charge", source_type="PYTHON_CALLABLE",
            source_id="charge", contract_version="1", owner="tests",
            input_schema=True, effect="WRITE",
        )
        runtime.register(contract, target, allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            return ModelResponse(parts=[ToolCallPart(tool_name="Charge", args={"amount": 1})])

        context = HostContext("alice", "agent", "tenant")
        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: context, FunctionModel(model)
        )
        run_task = asyncio.create_task(guarded.run("go"))
        await entered.wait()
        run_task.cancel()
        with pytest.raises(asyncio.CancelledError):
            await run_task
        replay = await runtime.invoke("charge", {"amount": 2}, context)
        assert replay.state == "DENIED"
        assert replay.reason_code == "UNRESOLVED_PRIOR_ACTION"
        assert calls == 1

    asyncio.run(scenario())


def test_agent_cancellation_before_tool_call_reaches_no_target(tmp_path: Path) -> None:
    async def scenario() -> None:
        key = tmp_path / "key"
        key.write_bytes(b"K" * 32)
        key.chmod(0o600)
        runtime = await Runtime.open(tmp_path / "journal.sqlite", "key-1", key, set())
        calls = 0
        in_model = asyncio.Event()

        def target(amount: int) -> int:
            nonlocal calls
            calls += 1
            return amount

        runtime.register(ToolContract(
            id="charge", name="Charge", source_type="PYTHON_CALLABLE",
            source_id="charge", contract_version="1", owner="tests",
            input_schema=True, effect="WRITE",
        ), target, allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            in_model.set()
            await asyncio.Event().wait()
            return ModelResponse(parts=[ToolCallPart(tool_name="Charge", args={"amount": 1})])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        run_task = asyncio.create_task(guarded.run("go"))
        await in_model.wait()
        run_task.cancel()
        with pytest.raises(asyncio.CancelledError):
            await run_task
        assert calls == 0

    asyncio.run(scenario())


def test_runtime_deadline_is_pre_dispatch_and_not_framework_retry(
    tmp_path: Path,
) -> None:
    async def scenario() -> None:
        key = tmp_path / "key"
        key.write_bytes(b"K" * 32)
        key.chmod(0o600)
        runtime = await Runtime.open(tmp_path / "journal.sqlite", "key-1", key, set())
        calls = 0

        def target(amount: int) -> int:
            nonlocal calls
            calls += 1
            return amount

        runtime.register(ToolContract(
            id="charge", name="Charge", source_type="PYTHON_CALLABLE",
            source_id="charge", contract_version="1", owner="tests",
            input_schema=True, effect="WRITE",
        ), target, allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            returns = [
                part for message in messages for part in message.parts
                if getattr(part, "part_kind", None) == "tool-return"
            ]
            if returns:
                assert len(returns) == 1
                assert returns[0].outcome == "success"
                assert returns[0].content["state"] == "FAILED_PRE_DISPATCH"
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(
                tool_name="Charge", args={"amount": 1}
            )])

        expired = datetime.now(UTC) - timedelta(seconds=1)
        guarded = await GuardedAgent.create(
            runtime, ["charge"],
            lambda: HostContext("alice", "agent", "tenant", deadline=expired),
            FunctionModel(model),
        )
        assert (await guarded.run("go")).output == "done"
        assert calls == 0

    asyncio.run(scenario())


def test_expired_core_approval_cannot_resume_deferred_framework_call(
    tmp_path: Path,
) -> None:
    if not hasattr(_native.NativeRuntime, "inject_expire_pending_approval"):
        pytest.skip("requires the fault-injection binding feature")

    async def scenario() -> None:
        key = tmp_path / "key"
        key.write_bytes(b"K" * 32)
        key.chmod(0o600)
        runtime = await Runtime.open(tmp_path / "journal.sqlite", "key-1", key, set())
        calls = 0

        def target(amount: int) -> int:
            nonlocal calls
            calls += 1
            return amount

        runtime.register(ToolContract(
            id="charge", name="Charge", source_type="PYTHON_CALLABLE",
            source_id="charge", contract_version="1", owner="tests",
            input_schema=True, effect="WRITE",
        ), target, allowed_principals={"alice"},
            policy=lambda *_: "REQUIRE_APPROVAL", policy_version="approval-v1",
            allowed_approvers={"tenant": {"ops"}})

        async def model(messages: Any, info: Any) -> ModelResponse:
            return ModelResponse(parts=[ToolCallPart(
                tool_name="Charge", args={"amount": 1}, tool_call_id="approval-call"
            )])

        context = HostContext("alice", "agent", "tenant")
        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: context, FunctionModel(model)
        )
        first = await guarded.run("go")
        assert isinstance(first.output, DeferredToolRequests)
        pending = guarded.toolset.pending["approval-call"]
        token = await runtime.issue_approval(
            pending.invocation_id, HostContext("ops", "agent", "tenant")
        )
        runtime._native.inject_expire_pending_approval(pending.invocation_id)
        expired = await runtime.resume(
            pending.invocation_id, token, pending.arguments, pending.context
        )
        assert expired.state == "APPROVAL_EXPIRED"
        assert calls == 0

    asyncio.run(scenario())
