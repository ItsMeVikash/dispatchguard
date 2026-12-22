"""Shared callable evidence classifications for the current Python adapter."""

from __future__ import annotations

import asyncio
from pathlib import Path

from dispatchguard import HostContext, Runtime, ToolContract


def runtime_at(path: Path) -> Runtime:
    key = path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    return Runtime(path / "journal.sqlite", "key-1", key, set(),
                   default_output_bytes=8)


def contract() -> ToolContract:
    return ToolContract(id="tool", name="Tool", source_type="PYTHON_CALLABLE",
                        source_id="tool", contract_version="1", owner="tests",
                        input_schema=True, effect="WRITE")


def test_confirmed_success_with_oversized_output_stays_success(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)
    runtime.register(contract(), lambda: "a" * 100, allowed_principals={"alice"})
    result = asyncio.run(runtime.invoke("tool", {}, HostContext("alice", "agent", "tenant")))
    assert result.state == "SUCCEEDED" and not result.unknown
    assert result.output_withheld and result.withheld_reason == "OUTPUT_TOO_LARGE"
    assert result.value is None and result.unresolved_record_id is None


def test_target_side_cancellation_is_unknown(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)

    async def target() -> None:
        raise asyncio.CancelledError

    runtime.register(contract(), target, allowed_principals={"alice"})
    result = asyncio.run(runtime.invoke("tool", {}, HostContext("alice", "agent", "tenant")))
    assert result.state == "UNKNOWN_AFTER_DISPATCH" and result.unknown
    assert result.retry_decision == "DENY_RETRY" and result.unresolved_record_id is not None
