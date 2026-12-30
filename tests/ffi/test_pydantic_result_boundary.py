"""Core-owned model metadata and read-only schema survive the native boundary."""

from __future__ import annotations

import asyncio
from dataclasses import replace
from pathlib import Path
from threading import Event

import pytest
from dispatchguard import HostContext, InvalidInvocationError, Runtime, ToolContract


def _runtime(tmp_path: Path) -> Runtime:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    return Runtime(tmp_path / "journal.sqlite", "key-1", key, set())


def _contract() -> ToolContract:
    return ToolContract(
        id="charge", name="Charge", source_type="PYTHON_CALLABLE",
        source_id="charge", contract_version="1", owner="tests",
        input_schema={"type": "object", "properties": {"amount": {"type": "integer"}}},
        description="Charge a balance", metadata={"secret": "CANARY_REGISTRY"},
        effect="WRITE", failure_semantics="UNKNOWN",
    )


def test_definition_is_read_only_and_redacted(tmp_path: Path) -> None:
    runtime = _runtime(tmp_path)
    runtime.register(_contract(), lambda amount: amount, allowed_principals={"alice"})
    definition = asyncio.run(runtime.registered_tool_definition("charge"))
    assert (definition.tool_id, definition.name, definition.description) == (
        "charge", "Charge", "Charge a balance"
    )
    assert definition.input_schema["type"] == "object"
    assert "CANARY_REGISTRY" not in repr(definition)
    with pytest.raises(InvalidInvocationError):
        asyncio.run(runtime.registered_tool_definition("missing"))


@pytest.mark.parametrize("raw", [
    '{"amount":1,"amount":2}', '{"amount":NaN}', '{"amount":Infinity}',
    '{"amount":9007199254740992}', "[" * 64 + "0" + "]" * 64,
])
def test_raw_framework_json_is_rejected_before_target(tmp_path: Path, raw: str) -> None:
    runtime = _runtime(tmp_path)
    calls = 0

    def target(amount: int) -> int:
        nonlocal calls
        calls += 1
        return amount

    runtime.register(_contract(), target, allowed_principals={"alice"})
    with pytest.raises(InvalidInvocationError) as error:
        asyncio.run(runtime.validate_framework_json(raw))
    assert error.value.code == "INVALID_INVOCATION"
    assert calls == 0


def test_core_result_metadata_preserves_unknown_and_reported_failure(tmp_path: Path) -> None:
    runtime = _runtime(tmp_path)
    context = HostContext("alice", "agent", "tenant")

    def target(amount: int) -> object:
        if amount == 1:
            return (value for value in [amount])
        raise ValueError("CANARY_TARGET_ERROR")

    runtime.register(_contract(), target, allowed_principals={"alice"})
    unknown = asyncio.run(runtime.invoke("charge", {"amount": 1}, context))
    assert (unknown.state, unknown.unknown, unknown.effect_uncertain, unknown.do_not_retry) == (
        "UNKNOWN_AFTER_DISPATCH", True, True, True
    )
    assert unknown.unresolved_record_id is not None
    assert unknown.outcome_certainty == "UNKNOWN"
    assert unknown.audit_event_id == unknown.audit_event["event_id"]
    assert unknown.model_message is not None and "may have occurred" in unknown.model_message
    assert "CANARY_TARGET_ERROR" not in unknown.model_message
    blocked = asyncio.run(runtime.invoke("charge", {"amount": 2}, context))
    assert blocked.state == "DENIED" and blocked.do_not_retry
    assert blocked.error is None and blocked.outcome_certainty == "CONFIRMED_NO_EFFECT"
    assert blocked.model_message == unknown.model_message

    atomic_path = tmp_path / "atomic"
    atomic_path.mkdir()
    atomic_runtime = _runtime(atomic_path)

    def fails(amount: int) -> None:
        raise ValueError("CANARY_TARGET_ERROR")

    atomic_runtime.register(
        replace(_contract(), failure_semantics="ATOMIC"),
        fails,
        allowed_principals={"alice"},
    )
    failure = asyncio.run(atomic_runtime.invoke("charge", {"amount": 2}, context))
    assert failure.state == "FAILED_REPORTED"
    assert failure.outcome_certainty == "REPORTED_FAILURE"
    assert failure.error is not None and failure.error.category == "LocalExecutionError"
    assert not failure.effect_uncertain
    assert failure.model_message == "The action reported a failure."


def test_raw_validation_keeps_event_loop_responsive(tmp_path: Path) -> None:
    runtime = _runtime(tmp_path)
    original = runtime._native
    entered = Event()
    release = Event()

    class BlockingValidation:
        def validate_framework_json(self, arguments: bytes) -> None:
            entered.set()
            assert release.wait(timeout=5)
            original.validate_framework_json(arguments)

    runtime._native = BlockingValidation()  # type: ignore[assignment]

    async def scenario() -> None:
        validation = asyncio.create_task(runtime.validate_framework_json('{"a":1}'))
        assert await asyncio.to_thread(entered.wait, 5)
        loop_ticked = asyncio.Event()
        asyncio.get_running_loop().call_soon(loop_ticked.set)
        await loop_ticked.wait()
        release.set()
        await validation

    asyncio.run(scenario())
