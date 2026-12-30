"""Deterministic safety cells for the matched fake-effect fixture."""

from __future__ import annotations

import asyncio
import json
from pathlib import Path

from dispatchguard import HostContext, Runtime, ToolContract

from tests.benchmarks.fixture import ARGUMENTS, PRINCIPAL, TENANT, EffectFixture


def test_lost_response_and_reworded_retry_never_duplicate_effect(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"benchmark-only-key-32-bytes-000001")
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "benchmark", key, set())
    fixture = EffectFixture(lose_response=True)
    runtime.register(
        ToolContract(id="effect", name="Effect", source_type="PYTHON_CALLABLE",
                     source_id="effect:v1", contract_version="1", owner="benchmark",
                     input_schema={"type": "object", "properties": {
                         "amount": {"type": "integer"}}, "required": ["amount"],
                         "additionalProperties": False}, effect="UNKNOWN",
                     failure_semantics="UNKNOWN",
                     scope_key_fn_identifier="constant:v1"),
        fixture.target, allowed_principals={PRINCIPAL},
        scope_key=lambda _arguments: "same-effect",
    )
    context = HostContext(PRINCIPAL, "benchmark-agent", TENANT)
    first = asyncio.run(runtime.invoke("effect", ARGUMENTS, context))
    assert first.state == "FAILED_REPORTED"
    assert first.outcome_certainty == "REPORTED_FAILURE"
    assert first.effect_uncertain and first.do_not_retry
    retry = asyncio.run(runtime.invoke("effect", {"amount": 4}, context))
    assert retry.state == "DENIED" and retry.error is None
    denied = asyncio.run(runtime.invoke("effect", ARGUMENTS, HostContext(
        "attacker", "benchmark-agent", TENANT)))
    assert denied.state == "DENIED"
    assert fixture.calls == 1 and fixture.effects == 3


def test_recorded_fault_matrix_keeps_unsupported_cells_explicit() -> None:
    record = json.loads((Path(__file__).parents[2] / "docs" / "benchmarks" /
                         "callable-macos-m2-2026-12-30.faults.json").read_text())
    cells = record["cells"]
    assert cells["dispatchguard_callable"]["target_calls"] == 1
    assert cells["dispatchguard_callable"]["reworded_guard"] == "DENIED"
    assert cells["dispatchguard_callable"]["unauthorized"] == "DENIED"
    assert cells["python_reference"]["reworded_guard"] == "unsupported"
    assert cells["dataoad_sqlite"]["observation"] == "UNKNOWN"
    assert cells["dataoad_sqlite"]["reconciliation"] == "CONFIRMED"
    assert cells["dataoad_sqlite"]["reconciliation_target_calls"] == 1
    assert cells["dataoad_sqlite"]["reworded_scope_guard"].startswith("unsupported:")
    assert all(cell["drift"].startswith("unsupported") for cell in cells.values())
