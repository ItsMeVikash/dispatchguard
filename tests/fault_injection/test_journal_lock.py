"""A locked journal fails before any callable is invoked."""

import asyncio
import subprocess
import sys
from pathlib import Path

import pytest
from dispatchguard import HostContext, JournalUnavailableError, Runtime, ToolContract


def test_lock_fails_closed(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    calls = 0

    def target(value: int) -> int:
        nonlocal calls
        calls += 1
        return value

    runtime.register(ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
        contract_version="1", owner="tests", input_schema=True, effect="WRITE",
        scope_key_fn_identifier="scope:v1",
    ), target, allowed_principals={"alice"}, scope_key=lambda _: "scope")
    locker = subprocess.Popen(
        [sys.executable, "-c",
         ("import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); "
          "c.execute('BEGIN IMMEDIATE'); print('locked', flush=True); sys.stdin.read()"),
         str(tmp_path / "journal.sqlite")],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    )
    try:
        assert locker.stdout is not None
        assert locker.stdout.readline().strip() == "locked"
        with pytest.raises(JournalUnavailableError) as error:
            asyncio.run(runtime.invoke("tool", {"value": 1, "secret": "LOCK_CANARY_48d"},
                                       HostContext("alice", "agent", "tenant")))
        assert error.value.code == "JOURNAL_UNAVAILABLE"
        assert "LOCK_CANARY_48d" not in str(error.value)
    finally:
        locker.terminate()
        locker.wait(timeout=5)
    assert calls == 0
