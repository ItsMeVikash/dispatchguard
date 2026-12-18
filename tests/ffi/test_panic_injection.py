"""Panic containment in a feature-gated native test build."""

import json
from pathlib import Path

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
    runtime.register(contract, ["alice"])
    with pytest.raises(_native.PanicContainedError) as before:
        runtime.inject_panic_before()
    assert before.value.code == "PANIC_CONTAINED"
    permit = runtime.begin("tool", b'{"x":1}', "scope", "alice", "agent", "tenant")
    with pytest.raises(_native.UnknownOutcomeError) as after:
        runtime.inject_panic_after(permit)
    assert after.value.code == "UNKNOWN_AFTER_DISPATCH"
    assert after.value.unknown is True
    assert after.value.do_not_retry is True
    recovered = _native.NativeRuntime(str(journal), "key-1", str(key), [])
    recovered.register(contract, ["alice"])
    with pytest.raises(_native.DispatchDeniedError) as blocked:
        recovered.begin("tool", b'{"x":2}', "scope", "alice", "agent", "tenant")
    assert blocked.value.code == "UNRESOLVED_PRIOR_ACTION"
