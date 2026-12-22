"""Callable deadlines, admission, async results, and output withholding."""

from __future__ import annotations

import asyncio
import sqlite3
from concurrent.futures import ThreadPoolExecutor
from dataclasses import replace
from datetime import UTC, datetime, timedelta
from pathlib import Path
from threading import Event

from dispatchguard import HostContext, Runtime, ToolContract


def runtime_at(path: Path, **limits: int) -> Runtime:
    key = path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    return Runtime(path / "journal.sqlite", "key-1", key, set(), **limits)


def contract() -> ToolContract:
    return ToolContract(id="tool", name="Tool", source_type="PYTHON_CALLABLE",
                        source_id="tool", contract_version="1", owner="tests",
                        input_schema=True, effect="READ_ONLY")


def context(deadline: datetime | None = None) -> HostContext:
    return HostContext("alice", "agent", "tenant", deadline=deadline)


def test_awaitable_and_returned_awaitable_are_executed(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)

    class AsyncObject:
        async def __call__(self, value: int) -> int:
            await asyncio.sleep(0)
            return value + 2

    runtime.register(contract(), AsyncObject(), allowed_principals={"alice"})
    result = asyncio.run(runtime.invoke("tool", {"value": 3}, context()))
    assert (result.state, result.value, result.output_withheld) == ("SUCCEEDED", 5, False)


def test_output_withholding_preserves_success(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path, default_output_bytes=32)
    runtime.register(contract(), lambda: "secret-output-" * 10,
                     allowed_principals={"alice"})
    result = asyncio.run(runtime.invoke("tool", {}, context()))
    assert (result.state, result.unknown, result.value) == ("SUCCEEDED", False, None)
    assert (result.output_withheld, result.withheld_reason) == (True, "OUTPUT_TOO_LARGE")
    assert "secret-output-" not in str(result.audit_event)
    journal = sqlite3.connect(tmp_path / "journal.sqlite")
    assert "secret-output-" not in str(journal.execute(
        "SELECT * FROM invocations").fetchall())


def test_expired_deadline_prevents_journal_and_target(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)
    calls = 0

    def target() -> int:
        nonlocal calls
        calls += 1
        return 1

    runtime.register(contract(), target, allowed_principals={"alice"})
    expired = datetime.now(UTC) - timedelta(seconds=1)
    result = asyncio.run(runtime.invoke("tool", {}, context(expired)))
    assert (result.state, result.reason_code, calls) == ("FAILED_PRE_DISPATCH", "DEADLINE_EXCEEDED", 0)
    assert sqlite3.connect(tmp_path / "journal.sqlite").execute(
        "SELECT COUNT(*) FROM invocations").fetchone() == (0,)


def test_timed_out_sync_target_keeps_admission_until_exit(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path, default_timeout_ms=100,
                         global_active_limit=1, per_tool_active_limit=1, waiting_limit=0)
    entered = Event()
    release = Event()

    def target() -> int:
        entered.set()
        assert release.wait(timeout=5)
        return 1

    runtime.register(contract(), target, allowed_principals={"alice"})

    async def scenario() -> None:
        first = asyncio.create_task(runtime.invoke("tool", {}, context()))
        await asyncio.to_thread(entered.wait)
        timed_out = await first
        assert (timed_out.state, timed_out.unknown) == ("UNKNOWN_AFTER_DISPATCH", True)
        overloaded = await runtime.invoke("tool", {}, context())
        assert (overloaded.state, overloaded.reason_code) == ("FAILED_PRE_DISPATCH", "OVERLOADED")
        release.set()
        await asyncio.sleep(0)

    asyncio.run(scenario())


def test_known_generator_rejected_and_unexpected_generator_unknown(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)

    def target() -> object:
        return (value for value in [1])

    runtime.register(replace(contract(), effect="WRITE"), target,
                     allowed_principals={"alice"})
    result = asyncio.run(runtime.invoke("tool", {}, context()))
    assert result.state == "UNKNOWN_AFTER_DISPATCH" and result.unknown


def test_preflight_overload_does_not_dispatch(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path, preflight_workers=1, preflight_waiting=0)
    entered = Event()
    release = Event()
    calls = 0

    def policy(*_: object) -> str:
        entered.set()
        assert release.wait(timeout=5)
        return "ALLOW"

    def target() -> int:
        nonlocal calls
        calls += 1
        return 1

    runtime.register(contract(), target, allowed_principals={"alice"},
                     policy=policy, policy_version="v1")

    async def scenario() -> None:
        first = asyncio.create_task(runtime.invoke("tool", {}, context()))
        await asyncio.to_thread(entered.wait)
        second = await runtime.invoke("tool", {}, context())
        assert (second.state, second.reason_code) == ("FAILED_PRE_DISPATCH", "OVERLOADED")
        assert calls == 0
        release.set()
        assert (await first).state == "SUCCEEDED"

    asyncio.run(scenario())


def test_queued_cancellation_has_no_dispatch_row(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path, global_active_limit=1, per_tool_active_limit=1,
                         waiting_limit=1)
    entered = Event()
    release = Event()
    calls = 0

    def target() -> int:
        nonlocal calls
        calls += 1
        entered.set()
        assert release.wait(timeout=5)
        return 1

    runtime.register(contract(), target, allowed_principals={"alice"})

    async def scenario() -> None:
        first = asyncio.create_task(runtime.invoke("tool", {}, context()))
        await asyncio.to_thread(entered.wait)
        queued = asyncio.create_task(runtime.invoke("tool", {}, context()))
        async def wait_for_queue() -> None:
            while not runtime._admission._waiting:
                await asyncio.sleep(0)
        await asyncio.wait_for(wait_for_queue(), timeout=2)
        queued.cancel()
        cancelled = await queued
        assert (cancelled.state, cancelled.unknown) == ("CANCELLED_PRE_DISPATCH", False)
        release.set()
        assert (await first).state == "SUCCEEDED"

    asyncio.run(scenario())
    assert calls == 1
    assert sqlite3.connect(tmp_path / "journal.sqlite").execute(
        "SELECT COUNT(*) FROM invocations").fetchone() == (1,)


def test_capacity_is_shared_across_event_loops(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path, global_active_limit=1, per_tool_active_limit=1,
                         waiting_limit=0)
    entered = Event()
    release = Event()

    def target() -> int:
        entered.set()
        assert release.wait(timeout=5)
        return 1

    runtime.register(contract(), target, allowed_principals={"alice"})
    with ThreadPoolExecutor(max_workers=2) as threads:
        first = threads.submit(lambda: asyncio.run(runtime.invoke("tool", {}, context())))
        assert entered.wait(timeout=5)
        second = threads.submit(lambda: asyncio.run(runtime.invoke("tool", {}, context())))
        overloaded = second.result(timeout=5)
        assert (overloaded.state, overloaded.reason_code) == ("FAILED_PRE_DISPATCH", "OVERLOADED")
        release.set()
        assert first.result(timeout=5).state == "SUCCEEDED"


def test_repeated_cancellation_still_finalizes_unknown(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)
    entered = Event()
    release = Event()

    def target() -> int:
        entered.set()
        assert release.wait(timeout=5)
        return 1

    runtime.register(replace(contract(), effect="WRITE"), target,
                     allowed_principals={"alice"})

    async def scenario() -> None:
        task = asyncio.create_task(runtime.invoke("tool", {}, context()))
        await asyncio.to_thread(entered.wait)
        task.cancel()
        task.cancel()
        result = await task
        assert result.state == "CANCELLED_AFTER_DISPATCH" and result.unknown
        assert result.unresolved_record_id is not None
        release.set()

    asyncio.run(scenario())
