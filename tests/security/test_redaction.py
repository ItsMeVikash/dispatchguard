"""Canaries in untrusted payloads never enter persistence or diagnostics."""

import asyncio
import json
import sqlite3
from pathlib import Path

import pytest
from dispatchguard import DispatchDeniedError, HostContext, Runtime


def test_canaries_stay_out_of_journal_audit_logs_and_errors(
    tmp_path: Path, caplog: pytest.LogCaptureFixture,
) -> None:
    argument_canary = "ARGUMENT_SECRET_7f6a"
    header_canary = "HEADER_SECRET_9b42"
    error_canary = "ERROR_SECRET_95d1"
    output_canary = "OUTPUT_SECRET_4a73"
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())

    def target(secret: str, headers: dict[str, str], fail: bool) -> str:
        if fail:
            raise ValueError(error_canary)
        return output_canary

    runtime.register("tool", target, effect="WRITE", failure_semantics="UNKNOWN",
                     allowed_principals={"alice"},
                     scope_key=lambda arguments: str(arguments["fail"]))
    context = HostContext("alice", "agent", "tenant")
    arguments = {"secret": argument_canary,
                 "headers": {"Authorization": header_canary}, "fail": False}
    success = asyncio.run(runtime.invoke("tool", arguments, context))
    assert success.value == output_canary
    arguments["fail"] = True
    failure = asyncio.run(runtime.invoke("tool", arguments, context))
    assert failure.state == "FAILED_REPORTED"
    with pytest.raises(DispatchDeniedError) as blocked:
        asyncio.run(runtime.invoke("tool", arguments, context))
    diagnostics = json.dumps([success.audit_event, failure.audit_event])
    diagnostics += str(blocked.value) + caplog.text
    connection = sqlite3.connect(tmp_path / "journal.sqlite")
    for table in ("invocations", "unresolved_actions"):
        diagnostics += repr(connection.execute(f"SELECT * FROM {table}").fetchall())
    for canary in (argument_canary, header_canary, error_canary, output_canary):
        assert canary not in diagnostics
