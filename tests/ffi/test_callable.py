"""FFI-inclusive behavior and security checks for the callable slice."""

import asyncio
import json
import sqlite3
from dataclasses import FrozenInstanceError, asdict, replace
from pathlib import Path
from threading import Event
from typing import Literal

import pytest
from dispatchguard import (
    DispatchDeniedError,
    DuplicateToolError,
    HostContext,
    InvalidContractError,
    InvalidInvocationError,
    Runtime,
    ToolContract,
    _native,
)
from dispatchguard.adapters.callable import call


def make_runtime(tmp_path: Path) -> Runtime:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    return Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"})


def tool_contract(effect: Literal["WRITE", "UNKNOWN"] = "WRITE",
                  failure_semantics: Literal["ATOMIC", "UNKNOWN"] = "UNKNOWN") -> ToolContract:
    return ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
        contract_version="1", owner="tests", input_schema=True,
        effect=effect, failure_semantics=failure_semantics,
        scope_key_fn_identifier="scope:v1",
    )


def test_success_and_reported_failure(tmp_path: Path) -> None:
    runtime = make_runtime(tmp_path)
    count = 0

    def target(value: int) -> int:
        nonlocal count
        count += 1
        if value < 0:
            raise ValueError("secret-output-canary")
        return value + 1

    runtime.register(tool_contract(), target, allowed_principals={"alice"},
                     scope_key=lambda _: "scope")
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

    runtime.register(tool_contract("UNKNOWN"), target, allowed_principals={"alice"},
                     scope_key=lambda _: "scope")
    invalid = asyncio.run(runtime.invoke("tool", {"value": 2**53},
                                         HostContext("alice", "agent", "tenant")))
    assert invalid.state == "REJECTED_INVALID"
    assert invalid.reason_code == "INVALID_INVOCATION"
    with pytest.raises(DispatchDeniedError) as denied:
        asyncio.run(runtime.invoke("tool", {"value": 1},
                                   HostContext("bob", "agent", "tenant")))
    assert denied.value.code == "DENIED"
    assert calls == 0
    connection = sqlite3.connect(tmp_path / "journal.sqlite")
    assert connection.execute("SELECT COUNT(*) FROM invocations").fetchone() == (0,)


def test_schema_rejection_precedes_scope_and_dispatch(tmp_path: Path) -> None:
    runtime = make_runtime(tmp_path)
    calls = 0
    scopes = 0

    def target(**_: object) -> None:
        nonlocal calls
        calls += 1

    def scope(_: dict[str, object]) -> str:
        nonlocal scopes
        scopes += 1
        return "scope"

    contract = replace(tool_contract(), input_schema={
        "$defs": {"positive": {"type": "integer", "minimum": 1}},
        "type": "object", "properties": {"amount": {"$ref": "#/$defs/positive"}},
        "required": ["amount"],
    })
    runtime.register(contract, target, allowed_principals={"alice"}, scope_key=scope)
    context = HostContext("alice", "agent", "tenant")
    rejected = asyncio.run(runtime.invoke("tool", {"amount": 0}, context))
    assert rejected.state == "REJECTED_INVALID"
    assert rejected.reason_code == "INVALID_INVOCATION"
    assert rejected.unknown is False
    assert rejected.retry_decision == "DENY_RETRY"
    assert scopes == calls == 0
    unknown = asyncio.run(runtime.invoke("missing", {"amount": 1}, context))
    assert unknown.state == "REJECTED_INVALID"
    assert scopes == calls == 0
    assert sqlite3.connect(tmp_path / "journal.sqlite").execute(
        "SELECT COUNT(*) FROM invocations").fetchone() == (0,)
    with pytest.raises(InvalidInvocationError):
        runtime._native.begin("tool", b'{"amount":0}', "scope", "alice", "agent", "tenant")
    too_large = asyncio.run(runtime.invoke("tool", {"padding": "x" * 1_048_576}, context))
    assert too_large.state == "REJECTED_INVALID"
    assert scopes == calls == 0
    success = asyncio.run(runtime.invoke("tool", {"amount": 1}, context))
    assert success.state == "SUCCEEDED"
    assert scopes == calls == 1


def test_native_rejects_duplicate_json_and_reused_permit(tmp_path: Path) -> None:
    runtime = make_runtime(tmp_path)
    native = runtime._native
    native.register(json.dumps(asdict(tool_contract())).encode(), ["alice"])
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

    runtime.register(tool_contract(), target, allowed_principals={"alice"},
                     scope_key=lambda _: "scope")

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

    runtime.register(tool_contract(), target, allowed_principals={"alice"}, scope_key=scope)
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

    runtime.register(tool_contract(), target, allowed_principals={"alice"},
                     scope_key=lambda _: "scope")
    with pytest.raises(DispatchDeniedError):
        asyncio.run(runtime.invoke("tool", {"principal_id": "alice"},
                                   HostContext("bob", "agent", "tenant")))
    assert calls == 0
    result = asyncio.run(runtime.invoke("tool", {"principal_id": "bob"},
                                        HostContext("alice", "agent", "tenant")))
    assert result.state == "SUCCEEDED"
    assert calls == 1


def test_registration_returns_immutable_rust_hashes_and_rejects_duplicates(
    tmp_path: Path,
) -> None:
    runtime = make_runtime(tmp_path)
    calls = 0

    def target(value: int) -> int:
        nonlocal calls
        calls += 1
        return value

    hashes = runtime.register(tool_contract(), target, allowed_principals={"alice"},
                              scope_key=lambda _: "scope")
    assert all(len(value) == 64 and value == value.lower() for value in (
        hashes.server_structural_hash, hashes.server_semantic_hash,
        hashes.local_contract_hash,
    ))
    with pytest.raises(FrozenInstanceError):
        hashes.local_contract_hash = "changed"  # type: ignore[misc]
    with pytest.raises(DuplicateToolError) as duplicate:
        runtime.register(replace(tool_contract(), contract_version="2"), target,
                         allowed_principals={"alice"}, scope_key=lambda _: "scope")
    assert duplicate.value.code == "DUPLICATE_TOOL"
    assert calls == 0


def test_invalid_contract_and_wrong_source_never_retain_target(tmp_path: Path) -> None:
    runtime = make_runtime(tmp_path)
    calls = 0

    def target(value: int) -> int:
        nonlocal calls
        calls += 1
        return value

    with pytest.raises(InvalidContractError) as missing_owner:
        runtime.register(replace(tool_contract(), owner=""), target,
                         allowed_principals={"alice"}, scope_key=lambda _: "scope")
    assert missing_owner.value.code == "INVALID_CONTRACT"
    with pytest.raises(InvalidContractError):
        runtime.register(replace(tool_contract(), source_type="MCP"), target,
                         allowed_principals={"alice"}, scope_key=lambda _: "scope")
    with pytest.raises(InvalidContractError):
        runtime.register(replace(tool_contract(), scope_key_fn_identifier="DEFAULT_PER_PRINCIPAL"),
                         target, allowed_principals={"alice"}, scope_key=lambda _: "scope")
    assert calls == 0
    assert "tool" not in runtime._tools


def test_default_scope_is_per_tenant_and_principal(tmp_path: Path) -> None:
    runtime = make_runtime(tmp_path)
    calls = 0

    def target(value: int) -> int:
        nonlocal calls
        calls += 1
        if value < 0:
            raise ValueError("failed")
        return value

    contract = replace(tool_contract("UNKNOWN"),
                       scope_key_fn_identifier="DEFAULT_PER_PRINCIPAL")
    runtime.register(contract, target, allowed_principals={"alice", "bob"})
    alice = HostContext("alice", "agent", "tenant")
    bob = HostContext("bob", "agent", "tenant")
    result = asyncio.run(runtime.invoke("tool", {"value": -1}, alice))
    assert result.state == "FAILED_REPORTED"
    assert asyncio.run(runtime.invoke("tool", {"value": 1}, bob)).state == "SUCCEEDED"
    with pytest.raises(DispatchDeniedError):
        asyncio.run(runtime.invoke("tool", {"value": 2}, alice))
    assert calls == 2
