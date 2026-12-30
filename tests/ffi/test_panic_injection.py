"""Panic containment in a feature-gated native test build."""

import json
import sqlite3
from pathlib import Path
from threading import Thread

import pytest
from dispatchguard import _native


def test_panics_are_typed_and_recovered(tmp_path: Path) -> None:
    if not hasattr(_native.NativeRuntime, "inject_panic_before"):
        pytest.skip("requires the fault-injection binding feature")
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    journal = tmp_path / "journal.sqlite"
    runtime = _native.NativeRuntime(str(journal), "key-1", str(key), [])
    contract = json.dumps({"id":"tool","name":"Tool","source_type":"PYTHON_CALLABLE",
        "source_id":"tool","contract_version":"1","owner":"tests","input_schema":True,
        "effect":"WRITE","failure_semantics":"UNKNOWN"}).encode()
    with pytest.raises(_native.PanicContainedError) as registration:
        runtime.inject_panic_registration(contract)
    assert registration.value.code == "PANIC_CONTAINED"
    assert "ffi-canary-never-store" not in str(registration.value)
    runtime.register(contract, ["alice"])
    with pytest.raises(_native.PanicContainedError) as before:
        runtime.inject_panic_before()
    assert before.value.code == "PANIC_CONTAINED"
    assert sqlite3.connect(journal).execute(
        "SELECT COUNT(*) FROM invocations").fetchone() == (0,)
    canary = "ffi-canary-never-store"
    permit = runtime.begin(
        "tool", json.dumps({"x": canary}).encode(), "scope", "alice", "agent", "tenant")
    with pytest.raises(_native.UnknownOutcomeError) as after:
        runtime.inject_panic_after(permit)
    assert after.value.code == "UNKNOWN_AFTER_DISPATCH"
    assert after.value.unknown is True
    assert after.value.do_not_retry is True
    assert canary not in str(after.value)
    rows = sqlite3.connect(journal).execute(
        "SELECT state, unknown_flag FROM invocations").fetchall()
    assert rows == [("DISPATCHING", 0)]
    assert canary not in str(sqlite3.connect(journal).execute(
        "SELECT * FROM invocations").fetchall())
    recovered = _native.NativeRuntime(str(journal), "key-1", str(key), [])
    recovered.register(contract, ["alice"])
    with pytest.raises(_native.DispatchDeniedError) as blocked:
        recovered.begin("tool", b'{"x":2}', "scope", "alice", "agent", "tenant")
    assert blocked.value.code == "UNRESOLVED_PRIOR_ACTION"


def test_mcp_post_dispatch_panic_is_unknown_and_redacted(tmp_path: Path) -> None:
    if not hasattr(_native.NativeRuntime, "inject_panic_after"):
        pytest.skip("requires the fault-injection binding feature")
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = _native.NativeRuntime(str(tmp_path / "journal.sqlite"), "key-1", str(key), [])
    contract = json.dumps({
        "id": "server/tool", "name": "tool", "source_type": "MCP",
        "source_id": "target-v1", "contract_version": "1", "owner": "host",
        "input_schema": True, "effect": "WRITE", "failure_semantics": "UNKNOWN",
        "structural_extensions": {"mcp_server_id": "server", "routing_headers": []},
    }).encode()
    hashes = runtime.register_mcp_contract(contract, ["alice"], [])
    runtime.configure_mcp_review("tenant", "server/tool", ["reviewer"],
                                 "REJECT", "REQUIRE_REVIEW", False)
    pin = (*hashes, "1")
    runtime.observe_mcp_contract("tenant", "server/tool", pin)
    assert runtime.review_mcp_contract("tenant", "server/tool", "reviewer", None, pin)
    permit = runtime.begin("server/tool", b'{"secret":"MCP_PANIC_CANARY"}',
                           "scope", "alice", "agent", "tenant")
    with pytest.raises(_native.UnknownOutcomeError) as error:
        runtime.inject_panic_after(permit)
    assert error.value.code == "UNKNOWN_AFTER_DISPATCH" and error.value.unknown
    assert error.value.do_not_retry is True
    assert "MCP_PANIC_CANARY" not in str(error.value)
    recovered = _native.NativeRuntime(str(tmp_path / "journal.sqlite"), "key-1", str(key), [])
    recovered.register_mcp_contract(contract, ["alice"], [])
    with pytest.raises(_native.DispatchDeniedError) as blocked:
        recovered.begin("server/tool", b"{}", "scope", "alice", "agent", "tenant")
    assert blocked.value.code == "UNRESOLVED_PRIOR_ACTION"


def test_new_audit_binding_releases_gil_during_blocking_core_work(tmp_path: Path) -> None:
    if not hasattr(_native.NativeRuntime, "inject_pause_audit_health"):
        pytest.skip("requires the fault-injection binding feature")
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = _native.NativeRuntime(str(tmp_path / "journal.sqlite"), "key-1", str(key), [])
    worker = Thread(target=runtime.inject_pause_audit_health, args=(500,))
    worker.start()
    try:
        while runtime.inject_pause_marker() == 0 and worker.is_alive():
            pass
        assert runtime.inject_pause_marker() == 1
    finally:
        worker.join(timeout=2)
    assert not worker.is_alive()
    assert runtime.inject_pause_marker() == 2


def test_mcp_review_commit_releases_gil(tmp_path: Path) -> None:
    if not hasattr(_native.NativeRuntime, "inject_pause_mcp_review"):
        pytest.skip("requires the fault-injection binding feature")
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = _native.NativeRuntime(str(tmp_path / "journal.sqlite"), "key-1", str(key), [])
    contract = json.dumps({
        "id": "server/tool", "name": "tool", "source_type": "MCP",
        "source_id": "target-v1", "contract_version": "1", "owner": "host",
        "input_schema": True,
        "structural_extensions": {"mcp_server_id": "server", "routing_headers": []},
    }).encode()
    hashes = runtime.register_mcp_contract(contract, ["alice"], [])
    runtime.configure_mcp_review("tenant", "server/tool", ["reviewer"],
                                 "REJECT", "REQUIRE_REVIEW", False)
    pin = (*hashes, "1")
    runtime.observe_mcp_contract("tenant", "server/tool", pin)
    outcome: list[bool] = []

    def commit() -> None:
        outcome.append(runtime.inject_pause_mcp_review(
            "tenant", "server/tool", "reviewer", pin, 500))

    worker = Thread(target=commit)
    worker.start()
    try:
        while runtime.inject_pause_marker() == 0 and worker.is_alive():
            pass
        assert runtime.inject_pause_marker() == 1
    finally:
        worker.join(timeout=2)
    assert not worker.is_alive()
    assert runtime.inject_pause_marker() == 2
    assert outcome == [True]
