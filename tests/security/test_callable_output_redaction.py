"""Withheld callable output stays out of durable and audit records."""

from __future__ import annotations

import asyncio
import sqlite3
from pathlib import Path

from dispatchguard import HostContext, Runtime, ToolContract


def test_output_canary_is_withheld_and_redacted(tmp_path: Path) -> None:
    canary = "DG-SECRET-OUTPUT-CANARY"
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set(),
                      default_output_bytes=16)
    runtime.register(ToolContract(id="tool", name="Tool", source_type="PYTHON_CALLABLE",
                                  source_id="tool", contract_version="1", owner="tests",
                                  input_schema=True, effect="READ_ONLY"),
                     lambda: {"secret": canary}, allowed_principals={"alice"})
    result = asyncio.run(runtime.invoke("tool", {}, HostContext("alice", "agent", "tenant")))
    assert result.state == "SUCCEEDED" and not result.unknown
    assert result.value is None and result.output_withheld
    assert result.withheld_reason == "OUTPUT_TOO_LARGE"
    assert canary not in str(result.audit_event)
    assert canary not in str(sqlite3.connect(tmp_path / "journal.sqlite").execute(
        "SELECT * FROM invocations").fetchall())
