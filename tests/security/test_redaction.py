"""Canaries in untrusted payloads never enter persistence or diagnostics."""

import asyncio
import json
import sqlite3
from pathlib import Path

import pytest
from dispatchguard import (
    HostContext,
    InvalidContractError,
    Runtime,
    ToolContract,
)


def test_canaries_stay_out_of_journal_audit_logs_and_errors(
    tmp_path: Path, caplog: pytest.LogCaptureFixture,
) -> None:
    argument_canary = "ARGUMENT_SECRET_7f6a"
    header_canary = "HEADER_SECRET_9b42"
    error_canary = "ERROR_SECRET_95d1"
    output_canary = "OUTPUT_SECRET_4a73"
    contract_canary = "CONTRACT_SECRET_8d21"
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())

    def target(secret: str, headers: dict[str, str], fail: bool) -> str:
        if fail:
            raise ValueError(error_canary)
        return output_canary

    runtime.register(ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
        contract_version="1", owner="tests", input_schema={"description": contract_canary},
        annotations={"hint": contract_canary}, metadata={"secret": contract_canary},
        effect="WRITE",
        scope_key_fn_identifier="fail-scope:v1",
    ), target, allowed_principals={"alice"},
        scope_key=lambda arguments: str(arguments["fail"]))
    correlation_canary = "CORRELATION_SECRET_40dd"
    context = HostContext("alice", "agent", "tenant", correlation_id=correlation_canary)
    arguments = {"secret": argument_canary,
                 "headers": {"Authorization": header_canary}, "fail": False}
    success = asyncio.run(runtime.invoke("tool", arguments, context))
    assert success.value == output_canary
    arguments["fail"] = True
    failure = asyncio.run(runtime.invoke("tool", arguments, context))
    assert failure.state == "FAILED_REPORTED"
    assert failure.outcome_certainty == "REPORTED_FAILURE"
    assert failure.error is not None
    blocked = asyncio.run(runtime.invoke("tool", arguments, context))
    assert blocked.state == "DENIED"
    diagnostics = json.dumps([success.audit_event, failure.audit_event])
    diagnostics += repr(success.error) + repr(failure.error) + repr(blocked) + caplog.text
    connection = sqlite3.connect(tmp_path / "journal.sqlite")
    for table in ("invocations", "unresolved_actions"):
        diagnostics += repr(connection.execute(f"SELECT * FROM {table}").fetchall())
    for canary in (argument_canary, header_canary, error_canary, output_canary,
                   contract_canary, correlation_canary):
        assert canary not in diagnostics


def test_rejected_contract_does_not_expose_canary(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    canary = "INVALID_CONTRACT_SECRET_84aa"
    contract = (
        '{"id":"tool","name":"Tool","source_type":"PYTHON_CALLABLE",'
        '"source_id":"fn","contract_version":"1","owner":"host",'
        f'"input_schema":{{"secret":"{canary}","secret":1}}}}'
    ).encode()
    with pytest.raises(InvalidContractError) as error:
        runtime._native.register(contract, ["alice"])
    assert error.value.code == "INVALID_CONTRACT"
    assert canary not in str(error.value)
    assert sqlite3.connect(tmp_path / "journal.sqlite").execute(
        "SELECT COUNT(*) FROM invocations"
    ).fetchone() == (0,)


def test_schema_rejection_redacts_argument_and_skips_target(
    tmp_path: Path, caplog: pytest.LogCaptureFixture,
) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    calls = 0

    def target(**_: object) -> None:
        nonlocal calls
        calls += 1

    runtime.register(ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
        contract_version="1", owner="tests",
        input_schema={"type": "object", "properties": {"secret": {"type": "integer"}}},
    ), target, allowed_principals={"alice"})
    canary = "REJECTED_ARGUMENT_SECRET_729"
    rejected = asyncio.run(runtime.invoke("tool", {"secret": canary},
                                          HostContext("alice", "agent", "tenant")))
    assert rejected.state == "REJECTED_INVALID"
    assert rejected.reason_code == "INVALID_INVOCATION"
    assert calls == 0
    rows = sqlite3.connect(tmp_path / "journal.sqlite").execute(
        "SELECT * FROM invocations").fetchall()
    assert rows == []
    assert canary not in repr(rejected) + repr(rows) + caplog.text


def test_backtracking_schema_is_rejected_before_target_retention(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    canary = "REGEX_SECRET_148"
    contract = ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
        contract_version="1", owner="tests",
        input_schema={"type": "object", "properties": {
            "value": {"type": "string", "pattern": "(a)\\1"}}},
        metadata={"secret": canary},
    )
    with pytest.raises(InvalidContractError) as error:
        runtime.register(contract, lambda **_: None, allowed_principals={"alice"})
    assert canary not in str(error.value)
    assert sqlite3.connect(tmp_path / "journal.sqlite").execute(
        "SELECT COUNT(*) FROM invocations").fetchone() == (0,)


def test_contract_repr_redacts_sensitive_fields() -> None:
    contract = ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="fn",
        contract_version="1", owner="host",
        input_schema={"secret": "SCHEMA_SECRET_13"},
        metadata={"secret": "META_SECRET_44"},
    )
    assert "SCHEMA_SECRET_13" not in repr(contract)
    assert "META_SECRET_44" not in repr(contract)


def test_approval_request_token_and_metadata_remain_out_of_runtime_surfaces(
    tmp_path: Path, caplog: pytest.LogCaptureFixture,
) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    calls = 0

    def target(secret: str) -> str:
        nonlocal calls
        calls += 1
        return "OUTPUT_SECRET_5e2"

    runtime.register(ToolContract(
        id="approved", name="Approved", source_type="PYTHON_CALLABLE",
        source_id="approved", contract_version="1", owner="tests", input_schema=True,
    ), target, allowed_principals={"alice"},
        policy=lambda *_: "REQUIRE_APPROVAL", policy_version="v1",
        allowed_approvers={"tenant": {"ops"}})
    context = HostContext("alice", "agent", "tenant",
                          {"private": "METADATA_SECRET_8f1"})
    pending = asyncio.run(runtime.invoke(
        "approved", {"secret": "ARGUMENT_SECRET_51c"}, context))
    assert pending.state == "AWAITING_APPROVAL" and calls == 0
    token = asyncio.run(runtime.issue_approval(
        pending.invocation_id, HostContext("ops", "agent", "tenant")))
    denied = asyncio.run(runtime.resume(
        pending.invocation_id, token + "modified",
        {"secret": "ARGUMENT_SECRET_51c"}, context))
    assert denied.state == "DENIED" and calls == 0
    diagnostics = repr(pending) + repr(denied) + caplog.text
    connection = sqlite3.connect(tmp_path / "journal.sqlite")
    for table in ("invocations", "unresolved_actions", "approval_nonces"):
        diagnostics += repr(connection.execute(f"SELECT * FROM {table}").fetchall())
    for canary in ("ARGUMENT_SECRET_51c", "METADATA_SECRET_8f1", token):
        assert canary not in diagnostics
