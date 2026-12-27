"""Dedicated 10,000-case feature-gated native panic containment campaign."""

from __future__ import annotations

import json
import os
import sqlite3
from pathlib import Path

import pytest
from dispatchguard import _native


@pytest.mark.skipif(
    os.environ.get("DG_FULL_FAULT_CAMPAIGN") != "1",
    reason="run only in the dedicated fault campaign",
)
def test_10000_panics_stay_inside_the_native_boundary(tmp_path: Path) -> None:
    assert hasattr(_native.NativeRuntime, "inject_panic_before")
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    journal = tmp_path / "journal.sqlite"
    runtime = _native.NativeRuntime(str(journal), "key-1", str(key), [])
    for case in range(10_000):
        with pytest.raises(_native.PanicContainedError) as caught:
            runtime.inject_panic_before()
        assert caught.value.code == "PANIC_CONTAINED", case
    assert sqlite3.connect(journal).execute(
        "SELECT COUNT(*) FROM invocations").fetchone() == (0,)

    contract = json.dumps({
        "id": "tool", "name": "Tool", "source_type": "PYTHON_CALLABLE",
        "source_id": "tool", "contract_version": "1", "owner": "tests",
        "input_schema": True, "effect": "WRITE",
    }).encode()
    runtime.register(contract, ["alice"])
    permit = runtime.begin("tool", b'{"x":1}', "scope", "alice", "agent", "tenant")
    with pytest.raises(_native.UnknownOutcomeError) as caught_after:
        runtime.inject_panic_after(permit)
    assert caught_after.value.unknown is True
    assert caught_after.value.do_not_retry is True
    recovered = _native.NativeRuntime(str(journal), "key-1", str(key), [])
    recovered.register(contract, ["alice"])
    with pytest.raises(_native.DispatchDeniedError) as blocked:
        recovered.begin("tool", b'{"x":2}', "scope", "alice", "agent", "tenant")
    assert blocked.value.code == "UNRESOLVED_PRIOR_ACTION"
