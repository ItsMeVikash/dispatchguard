"""A saturated policy preflight rejects excess calls before dispatch."""

from __future__ import annotations

import asyncio
import sqlite3
import tracemalloc
from pathlib import Path
from threading import Event

from dispatchguard import HostContext, Runtime, ToolContract


def test_tenfold_preflight_overload_is_bounded(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set(),
                      preflight_workers=1, preflight_waiting=0)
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

    runtime.register(ToolContract(id="tool", name="Tool", source_type="PYTHON_CALLABLE",
                                  source_id="tool", contract_version="1", owner="tests",
                                  input_schema=True, effect="READ_ONLY"), target,
                     allowed_principals={"alice"}, policy=policy, policy_version="v1")
    host = HostContext("alice", "agent", "tenant")

    async def scenario() -> None:
        first = asyncio.create_task(runtime.invoke("tool", {}, host))
        await asyncio.to_thread(entered.wait)
        excess = await asyncio.gather(*(runtime.invoke("tool", {}, host) for _ in range(10)))
        assert all((item.state, item.reason_code) == ("FAILED_PRE_DISPATCH", "OVERLOADED")
                   for item in excess)
        assert all(item.outcome_certainty == "CONFIRMED_NO_EFFECT" and
                   item.error is not None and item.error.code == "OVERLOADED"
                   for item in excess)
        assert calls == 0
        assert sqlite3.connect(tmp_path / "journal.sqlite").execute(
            "SELECT COUNT(*) FROM invocations").fetchone() == (0,)
        release.set()
        assert (await first).state == "SUCCEEDED"

    asyncio.run(scenario())


def test_tenfold_callable_admission_overload_has_bounded_work(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(
        tmp_path / "journal.sqlite", "key-1", key, set(),
        global_active_limit=1, per_tool_active_limit=1, waiting_limit=0,
        preflight_workers=2, preflight_waiting=0,
    )
    entered = Event()
    release = Event()
    calls = 0

    def target() -> int:
        nonlocal calls
        calls += 1
        entered.set()
        assert release.wait(timeout=5)
        return 1

    runtime.register(
        ToolContract(
            id="tool", name="Tool", source_type="PYTHON_CALLABLE",
            source_id="tool", contract_version="1", owner="tests",
            input_schema=True, effect="READ_ONLY",
        ),
        target, allowed_principals={"alice"},
    )
    host = HostContext("alice", "agent", "tenant")

    async def scenario() -> None:
        first = asyncio.create_task(runtime.invoke("tool", {}, host))
        await asyncio.to_thread(entered.wait)
        tracemalloc.start()
        try:
            excess = await asyncio.gather(*(
                runtime.invoke("tool", {}, host) for _ in range(10)
            ))
            _, peak_bytes = tracemalloc.get_traced_memory()
            active = runtime._admission._active
            waiting = len(runtime._admission._waiting)
            target_threads = len(runtime._target_workers._threads)
            preflight_threads = len(runtime._preflight._executor._threads)
        finally:
            tracemalloc.stop()
            release.set()
        assert all(
            (item.state, item.reason_code) ==
            ("FAILED_PRE_DISPATCH", "OVERLOADED")
            for item in excess
        )
        assert all(item.outcome_certainty == "CONFIRMED_NO_EFFECT" and
                   item.error is not None and item.error.code == "OVERLOADED"
                   for item in excess)
        assert active == 1
        assert waiting == 0
        assert target_threads <= 1
        assert preflight_threads <= 2
        assert peak_bytes < 8_000_000
        assert calls == 1
        assert (await first).state == "SUCCEEDED"

    asyncio.run(scenario())
    assert calls == 1
