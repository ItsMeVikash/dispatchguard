"""The optional crossing probe cannot authorize tool execution."""

from __future__ import annotations

import json
import sqlite3
from pathlib import Path

import pytest
from dispatchguard import Runtime, ToolContract, _native


def test_feature_gated_ffi_probe_is_identity_only() -> None:
    probe = getattr(_native, "benchmark_ffi_roundtrip", None)
    if probe is None:
        pytest.skip("requires the benchmark-probe binding feature")
    assert probe(0) == 0
    assert probe(2**64 - 1) == 2**64 - 1
    with pytest.raises(OverflowError):
        probe(2**64)


def test_local_check_probe_grants_no_dispatch_authority(tmp_path: Path) -> None:
    if not hasattr(_native.NativeRuntime, "benchmark_local_checks"):
        pytest.skip("requires the benchmark-probe binding feature")
    key = tmp_path / "key"
    key.write_bytes(b"benchmark-only-key-32-bytes-000001")
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "benchmark", key, set())
    calls = 0

    def target() -> None:
        nonlocal calls
        calls += 1

    runtime.register(ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
        contract_version="1", owner="benchmark", input_schema=True,
        effect="WRITE"), target, allowed_principals={"alice"})
    timings = runtime._native.benchmark_local_checks(
        "tool", json.dumps({}).encode(), "scope", "alice", "agent", "tenant")
    assert len(timings) == 5 and all(value >= 0 for value in timings)
    with pytest.raises(_native.DispatchDeniedError):
        runtime._native.benchmark_local_checks(
            "tool", b"{}", "scope", "attacker", "agent", "tenant")
    assert calls == 0
    assert sqlite3.connect(tmp_path / "journal.sqlite").execute(
        "SELECT COUNT(*) FROM invocations").fetchone() == (0,)
