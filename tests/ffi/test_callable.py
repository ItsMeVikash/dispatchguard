"""FFI-inclusive behavior and security checks for the callable slice."""

import asyncio
import json
import sqlite3
from pathlib import Path
from threading import Event

import pytest
from dispatchguard import (
    DispatchDeniedError,
    HostContext,
    InvalidInvocationError,
    Runtime,
    _native,
)
from dispatchguard.adapters.callable import call


def make_runtime(tmp_path: Path) -> Runtime:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    return Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"})


def test_success_and_reported_failure(tmp_path: Path) -> None:
    runtime = make_runtime(tmp_path)
    count = 0

    def target(value: int) -> int:
        nonlocal count
        count += 1
        if value < 0:
            raise ValueError("secret-output-canary")
        return value + 1

    runtime.register("tool", target, effect="WRITE", failure_semantics="UNKNOWN",
                     allowed_principals={"alice"}, scope_key=lambda _: "scope")
    context = HostContext("alice", "agent", "tenant")
    success = asyncio.run(runtime.invoke("tool", {"value": 1}, context))
    assert (success.state, success.value, success.unknown) == ("SUCCEEDED", 2, False)
    failure = asyncio.run(runtime.invoke("tool", {"value": -1}, context))
    assert failure.state == "FAILED_REPORTED"
    assert failure.retry_decision == "DENY_RETRY"
    assert failure.unresolved_record_id is not None
    assert count == 2
    assert "secret-output-canary" not in json.dumps(failure.audit_event)
    with pytest.raises(DispatchDeniedError) as blocked:
        asyncio.run(runtime.invoke("tool", {"value": 3}, context))
    assert blocked.value.code == "UNRESOLVED_PRIOR_ACTION"
    assert count == 2
    asyncio.run(runtime.resolve(failure.unresolved_record_id, "APPLIED",
                                HostContext("ops", "agent", "tenant")))
    assert asyncio.run(runtime.invoke("tool", {"value": 3}, context)).state == "SUCCEEDED"


def test_invalid_and_denied_never_call_target(tmp_path: Path) -> None:
    runtime = make_runtime(tmp_path)
    calls = 0

    def target(**_: object) -> None:
        nonlocal calls
        calls += 1

    runtime.register("tool", target, effect="UNKNOWN", failure_semantics="UNKNOWN",
                     allowed_principals={"alice"}, scope_key=lambda _: "scope")
    with pytest.raises(InvalidInvocationError) as invalid:
        asyncio.run(runtime.invoke("tool", {"value": 2**53},
                                   HostContext("alice", "agent", "tenant")))
    assert invalid.value.code == "INVALID_INVOCATION"
    with pytest.raises(DispatchDeniedError) as denied:
        asyncio.run(runtime.invoke("tool", {"value": 1},
                                   HostContext("bob", "agent", "tenant")))
    assert denied.value.code == "DENIED"
    assert calls == 0
    connection = sqlite3.connect(tmp_path / "journal.sqlite")
    assert connection.execute("SELECT COUNT(*) FROM invocations").fetchone() == (0,)


def test_native_rejects_duplicate_json_and_reused_permit(tmp_path: Path) -> None:
    runtime = make_runtime(tmp_path)
    native = runtime._native
    native.register("tool", "WRITE", "UNKNOWN", ["alice"])
    with pytest.raises(InvalidInvocationError) as invalid:
        native.validate(b'{"x":1,"x":2}')
    assert invalid.value.code == "INVALID_INVOCATION"
    permit = native.begin("tool", b'{"x":1}', "scope", "alice", "agent", "tenant")
    native.consume(permit)
    with pytest.raises(_native.InvalidPermitError):
        native.consume(permit)
    result = native.finalize(permit, "UNKNOWN_AFTER_DISPATCH")
    assert result.unknown is True
    assert result.retry_decision == "DENY_RETRY"


def test_callable_adapter_refuses_missing_permit() -> None:
    calls = 0

    def target(value: int) -> int:
        nonlocal calls
        calls += 1
        return value

    with pytest.raises(_native.InvalidPermitError):
        call(None, target, {"value": 1})  # type: ignore[arg-type]
    assert calls == 0


def test_cancellation_after_dispatch_is_unknown(tmp_path: Path) -> None:
    runtime = make_runtime(tmp_path)
    entered = Event()
    release = Event()

    def target(value: int) -> int:
        entered.set()
        assert release.wait(timeout=5)
        return value

    runtime.register("tool", target, effect="WRITE", failure_semantics="UNKNOWN",
                     allowed_principals={"alice"}, scope_key=lambda _: "scope")

    async def scenario() -> None:
        task = asyncio.create_task(runtime.invoke("tool", {"value": 1},
                                                  HostContext("alice", "agent", "tenant")))
        await asyncio.to_thread(entered.wait)
        task.cancel()
        result = await task
        assert result.unknown is True
        assert result.state == "UNKNOWN_AFTER_DISPATCH"
        assert result.retry_decision == "DENY_RETRY"
        release.set()

    asyncio.run(scenario())


def test_scope_callback_cannot_change_dispatched_arguments(tmp_path: Path) -> None:
    runtime = make_runtime(tmp_path)
    seen: list[int] = []

    def scope(arguments: dict[str, int]) -> str:
        arguments["value"] = 999
        return "scope"

    def target(value: int) -> int:
        seen.append(value)
        return value

    runtime.register("tool", target, effect="WRITE", failure_semantics="UNKNOWN",
                     allowed_principals={"alice"}, scope_key=scope)
    provided = {"value": 7}
    result = asyncio.run(runtime.invoke("tool", provided,
                                        HostContext("alice", "agent", "tenant")))
    assert result.value == 7
    assert seen == [7]
    assert provided == {"value": 7}


def test_argument_identity_cannot_override_host_context(tmp_path: Path) -> None:
    runtime = make_runtime(tmp_path)
    calls = 0

    def target(principal_id: str) -> str:
        nonlocal calls
        calls += 1
        return principal_id

    runtime.register("tool", target, effect="WRITE", failure_semantics="UNKNOWN",
                     allowed_principals={"alice"}, scope_key=lambda _: "scope")
    with pytest.raises(DispatchDeniedError):
        asyncio.run(runtime.invoke("tool", {"principal_id": "alice"},
                                   HostContext("bob", "agent", "tenant")))
    assert calls == 0
    result = asyncio.run(runtime.invoke("tool", {"principal_id": "bob"},
                                        HostContext("alice", "agent", "tenant")))
    assert result.state == "SUCCEEDED"
    assert calls == 1
