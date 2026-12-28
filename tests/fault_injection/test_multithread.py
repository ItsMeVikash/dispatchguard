"""Concurrent event loops share one runtime's admission and approval state."""

from __future__ import annotations

import asyncio
import sqlite3
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Event

from dispatchguard import HostContext, Runtime, ToolContract


def runtime_at(path: Path, **limits: int) -> Runtime:
    key = path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    return Runtime(path / "journal.sqlite", "key-1", key, set(), **limits)


def contract() -> ToolContract:
    return ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
        contract_version="1", owner="tests", input_schema=True, effect="READ_ONLY",
    )


def host(principal: str = "alice") -> HostContext:
    return HostContext(principal, "agent", "tenant")


def test_many_event_loops_share_bounded_capacity(tmp_path: Path) -> None:
    runtime = runtime_at(
        tmp_path, global_active_limit=1, per_tool_active_limit=1,
        waiting_limit=0,
    )
    entered = Event()
    release = Event()
    calls = 0

    def target() -> int:
        nonlocal calls
        calls += 1
        entered.set()
        assert release.wait(timeout=10)
        return calls

    runtime.register(contract(), target, allowed_principals={"alice"})
    with ThreadPoolExecutor(max_workers=17) as threads:
        first = threads.submit(lambda: asyncio.run(runtime.invoke("tool", {}, host())))
        assert entered.wait(timeout=5)
        excess = [
            threads.submit(lambda: asyncio.run(runtime.invoke("tool", {}, host())))
            for _ in range(64)
        ]
        try:
            results = [future.result(timeout=5) for future in excess]
            assert all(
                (result.state, result.reason_code) ==
                ("FAILED_PRE_DISPATCH", "OVERLOADED")
                for result in results
            )
            assert calls == 1
            assert sqlite3.connect(tmp_path / "journal.sqlite").execute(
                "SELECT COUNT(*) FROM invocations").fetchone() == (1,)
        finally:
            release.set()
        assert first.result(timeout=5).state == "SUCCEEDED"
    assert calls == 1


def test_many_threads_can_use_one_approval_only_once(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)
    calls = 0

    def target() -> int:
        nonlocal calls
        calls += 1
        return calls

    runtime.register(
        contract(), target, allowed_principals={"alice"},
        policy=lambda *_: "REQUIRE_APPROVAL", policy_version="v1",
        allowed_approvers={"tenant": {"ops"}},
        policy_timeout_ms=5_000, policy_workers=32,
    )
    pending = asyncio.run(runtime.invoke("tool", {}, host()))
    assert pending.state == "AWAITING_APPROVAL" and calls == 0
    token = asyncio.run(runtime.issue_approval(pending.invocation_id, host("ops")))

    with ThreadPoolExecutor(max_workers=16) as threads:
        futures = [
            threads.submit(
                lambda: asyncio.run(runtime.resume(
                    pending.invocation_id, token, {}, host(),
                )),
            )
            for _ in range(16)
        ]
        results = [future.result(timeout=10) for future in futures]
    assert sum(result.state == "SUCCEEDED" for result in results) == 1, [
        (result.state, result.reason_code) for result in results
    ]
    assert all(
        result.state in {"SUCCEEDED", "DENIED"}
        or (result.state, result.reason_code) == ("FAILED_PRE_DISPATCH", "OVERLOADED")
        for result in results
    ), sorted({(result.state, result.reason_code) for result in results})
    assert calls == 1
    assert sqlite3.connect(tmp_path / "journal.sqlite").execute(
        "SELECT COUNT(*) FROM invocations").fetchone() == (1,)
