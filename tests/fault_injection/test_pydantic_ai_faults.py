"""Journal faults remain fail-closed through a guarded framework run."""

from __future__ import annotations

import asyncio
import os
import subprocess
import sys
from pathlib import Path
from typing import Any

import pytest

pytest.importorskip("pydantic_ai")

from dispatchguard import (
    HostContext,
    JournalUnavailableError,
    Runtime,
    ToolContract,
    _native,
)
from dispatchguard.integrations.pydantic_ai import GuardedAgent
from pydantic_ai.messages import ModelResponse, TextPart, ToolCallPart
from pydantic_ai.models.function import FunctionModel


def test_locked_journal_issues_no_target_call(tmp_path: Path) -> None:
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
            return ModelResponse(parts=[ToolCallPart(tool_name="Charge", args={"amount": 1})])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        locker = await asyncio.to_thread(subprocess.Popen,
            [sys.executable, "-c", (
                "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); "
                "c.execute('BEGIN IMMEDIATE'); print('locked', flush=True); sys.stdin.read()"
            ), str(tmp_path / "journal.sqlite")],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
        )
        try:
            assert locker.stdout is not None
            assert await asyncio.to_thread(locker.stdout.readline) == "locked\n"
            with pytest.raises(JournalUnavailableError) as error:
                await guarded.run("go")
            assert error.value.code == "JOURNAL_UNAVAILABLE"
        finally:
            await asyncio.to_thread(locker.terminate)
            await asyncio.to_thread(locker.wait, timeout=5)
        assert calls == 0

    asyncio.run(scenario())


@pytest.mark.parametrize("kind", ["FULL", "READONLY", "BUSY"])
def test_injected_dispatch_commit_failure_calls_no_target(
    tmp_path: Path, monkeypatch: Any, kind: str
) -> None:
    if not hasattr(_native.NativeRuntime, "inject_panic_before"):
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
        ), target, allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            return ModelResponse(parts=[ToolCallPart(tool_name="Charge", args={"amount": 1})])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        monkeypatch.setenv("DG_JOURNAL_FAIL_AT", "dispatch:before-commit")
        monkeypatch.setenv("DG_JOURNAL_FAIL_KIND", kind)
        with pytest.raises(JournalUnavailableError) as error:
            await guarded.run("go")
        assert error.value.code == "JOURNAL_UNAVAILABLE"
        assert calls == 0

    asyncio.run(scenario())


def test_injected_finalization_failure_returns_unknown_and_replay_guard(
    tmp_path: Path, monkeypatch: Any
) -> None:
    if not hasattr(_native.NativeRuntime, "inject_panic_before"):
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

        contract = ToolContract(
            id="charge", name="Charge", source_type="PYTHON_CALLABLE",
            source_id="charge", contract_version="1", owner="tests",
            input_schema=True, effect="WRITE",
        )
        runtime.register(contract, target, allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            returns = [
                part for message in messages for part in message.parts
                if getattr(part, "part_kind", None) == "tool-return"
            ]
            if returns:
                assert returns[-1].content["state"] == "UNKNOWN_AFTER_DISPATCH"
                assert returns[-1].content["unknown"] is True
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(tool_name="Charge", args={"amount": 1})])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        monkeypatch.setenv("DG_JOURNAL_FAIL_AT", "finalize:before-commit")
        monkeypatch.setenv("DG_JOURNAL_FAIL_KIND", "FULL")
        assert (await guarded.run("go")).output == "done"
        assert calls == 1
        monkeypatch.delenv("DG_JOURNAL_FAIL_AT")
        monkeypatch.delenv("DG_JOURNAL_FAIL_KIND")
        restarted = await Runtime.open(
            tmp_path / "journal.sqlite", "key-1", key, set()
        )
        restarted.register(contract, target, allowed_principals={"alice"})
        replay = await restarted.invoke(
            "charge", {"amount": 2}, HostContext("alice", "agent", "tenant")
        )
        assert replay.state == "DENIED"
        assert calls == 1

    asyncio.run(scenario())


def test_process_kill_at_guard_commit_recovers_before_model_replay(
    tmp_path: Path
) -> None:
    if not hasattr(_native.NativeRuntime, "inject_panic_before"):
        pytest.skip("requires the fault-injection binding feature")

    async def scenario() -> None:
        key = tmp_path / "key"
        key.write_bytes(b"K" * 32)
        key.chmod(0o600)
        journal = tmp_path / "journal.sqlite"
        child = Path(__file__).with_name("pydantic_kill_child.py")
        env = dict(os.environ)
        env["DG_JOURNAL_CHECKPOINT"] = "finalize:after-guard"
        env["PYDANTIC_AI_NO_BANNER"] = "1"
        env["PYDANTIC_AI_NO_VERSION_CHECK"] = "1"
        process = await asyncio.to_thread(
            subprocess.Popen,
            [sys.executable, str(child), str(journal), str(key)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True, env=env,
        )
        try:
            assert process.stdout is not None
            marker = await asyncio.wait_for(
                asyncio.to_thread(process.stdout.readline), timeout=10
            )
            assert marker.strip() == "JOURNAL_CHECKPOINT_READY:finalize:after-guard"
        finally:
            process.kill()
            await asyncio.to_thread(process.wait, timeout=5)

        runtime = await Runtime.open(journal, "key-1", key, set())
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
                assert returns[-1].content["state"] == "DENIED"
                return ModelResponse(parts=[TextPart("done")])
            return ModelResponse(parts=[ToolCallPart(tool_name="Charge", args={"amount": 2})])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        assert (await guarded.run("go")).output == "done"
        assert calls == 0

    asyncio.run(scenario())
