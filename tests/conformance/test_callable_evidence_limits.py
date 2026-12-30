"""Shared callable evidence classifications for the current Python adapter."""

from __future__ import annotations

import asyncio
from datetime import UTC, datetime, timedelta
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
    assert result.outcome_certainty == "CONFIRMED_SUCCESS" and result.error is None


def test_target_side_cancellation_is_unknown(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)

    async def target() -> None:
        raise asyncio.CancelledError

    runtime.register(contract(), target, allowed_principals={"alice"})
    result = asyncio.run(runtime.invoke("tool", {}, HostContext("alice", "agent", "tenant")))
    assert result.state == "UNKNOWN_AFTER_DISPATCH" and result.unknown
    assert result.retry_decision == "DENY_RETRY" and result.unresolved_record_id is not None
    assert result.outcome_certainty == "UNKNOWN"
    assert result.error is None


def test_reported_lost_response_keeps_uncertain_effect_and_guard(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)
    calls = 0

    def target() -> None:
        nonlocal calls
        calls += 1
        raise TimeoutError("response lost after effect")

    runtime.register(contract(), target, allowed_principals={"alice"})
    host = HostContext("alice", "agent", "tenant")
    first = asyncio.run(runtime.invoke("tool", {}, host))
    assert first.state == "FAILED_REPORTED"
    assert first.outcome_certainty == "REPORTED_FAILURE"
    assert first.effect_uncertain and first.do_not_retry
    assert first.error is not None and first.error.category == "LocalExecutionError"
    blocked = asyncio.run(runtime.invoke("tool", {}, host))
    assert blocked.state == "DENIED" and blocked.error is None
    assert calls == 1


def test_expired_deadline_is_no_effect_and_never_calls_target(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)
    calls = 0

    def target() -> None:
        nonlocal calls
        calls += 1

    runtime.register(contract(), target, allowed_principals={"alice"})
    host = HostContext("alice", "agent", "tenant",
                       deadline=datetime.now(UTC) - timedelta(seconds=1))
    result = asyncio.run(runtime.invoke("tool", {}, host))
    assert result.state == "FAILED_PRE_DISPATCH" and not result.unknown
    assert result.outcome_certainty == "CONFIRMED_NO_EFFECT"
    assert result.error is not None and result.error.category == "Timeout"
    assert calls == 0
