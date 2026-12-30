"""Pinned local callable fault comparison with explicit unsupported cells."""

from __future__ import annotations

import argparse
import asyncio
import json
import tempfile
from pathlib import Path

from dispatchguard import HostContext, Runtime, ToolContract

from reference.execution_baseline import execute_once
from tests.benchmarks.fixture import ARGUMENTS, PRINCIPAL, TENANT, EffectFixture
from tests.benchmarks.run_callable import MANIFEST, _checked_datoad


async def run(datoad_checkout: Path) -> dict[str, object]:
    dataoad = _checked_datoad(datoad_checkout)
    reference = EffectFixture(lose_response=True)
    reference_result = execute_once(reference.target, ARGUMENTS)
    dataoad_fixture = EffectFixture(lose_response=True)
    with tempfile.TemporaryDirectory(prefix="dispatchguard-fault-bench-") as work:
        root = Path(work)
        ledger = dataoad.SQLiteLedger(root / "dataoad.sqlite")
        runner = dataoad.ActionRunner(ledger)
        dataoad_result = await runner.execute(
            "effect", lambda: dataoad_fixture.target(**ARGUMENTS),
            request=ARGUMENTS, idempotency_key="one-intended-effect", risk="financial",
            provider_reference="fixture-operation-1",
        )
        if dataoad_result.status.value != "UNKNOWN":
            raise AssertionError("Dataoad did not preserve the lost response as UNKNOWN")
        reconciled = await runner.reconcile(
            dataoad_result.receipt.action_id,
            lambda receipt: dataoad.VerificationResult.confirmed(
                "fixture counter confirms the effect",
                verified_provider_reference=receipt.provider_reference,
            ),
        )
        if reconciled.status.value != "CONFIRMED" or dataoad_fixture.calls != 1:
            raise AssertionError("Dataoad reconciliation repeated or lost the effect")
        key = root / "key"
        key.write_bytes(b"benchmark-only-key-32-bytes-000001")
        key.chmod(0o600)
        runtime = await Runtime.open(root / "dispatchguard.sqlite", "benchmark", key, set())
        guarded_fixture = EffectFixture(lose_response=True)
        runtime.register(
            ToolContract(id="effect", name="Effect", source_type="PYTHON_CALLABLE",
                         source_id="effect:v1", contract_version="1", owner="benchmark",
                         input_schema={"type": "object", "properties": {
                             "amount": {"type": "integer"}}, "required": ["amount"],
                             "additionalProperties": False}, effect="UNKNOWN",
                         failure_semantics="UNKNOWN",
                         scope_key_fn_identifier="constant:v1"),
            guarded_fixture.target, allowed_principals={PRINCIPAL},
            scope_key=lambda _arguments: "same-effect",
        )
        host = HostContext(PRINCIPAL, "benchmark-agent", TENANT)
        guarded_result = await runtime.invoke("effect", ARGUMENTS, host)
        blocked = await runtime.invoke("effect", {"amount": 4}, host)
        unauthorized = await runtime.invoke("effect", ARGUMENTS,
                                            HostContext("attacker", "benchmark-agent", TENANT))
        if guarded_result.state != "FAILED_REPORTED" or not guarded_result.effect_uncertain:
            raise AssertionError("guarded callable did not preserve uncertain reported failure")
        if blocked.state != "DENIED" or unauthorized.state != "DENIED":
            raise AssertionError("guard or authorization did not block the target")
        if guarded_fixture.calls != 1:
            raise AssertionError("duplicate guarded dispatch")
        return {
            "schema": 1, "kind": "callable_fault_matrix", "manifest": MANIFEST,
            "fixture": {"arguments": ARGUMENTS, "lost_response": "effect then TimeoutError"},
            "cells": {
                "python_reference": {"observation": reference_result.status,
                                     "target_calls": reference.calls,
                                     "reworded_guard": "unsupported",
                                     "authorization": "unsupported",
                                     "drift": "unsupported"},
                "dataoad_sqlite": {"observation": dataoad_result.status.value,
                                   "target_calls": dataoad_fixture.calls,
                                   "reconciliation": reconciled.status.value,
                                   "reconciliation_target_calls": dataoad_fixture.calls,
                                   "reworded_scope_guard": "unsupported: action-key receipt differs from DispatchGuard scope guard",
                                   "authorization": "unsupported",
                                   "drift": "unsupported"},
                "dispatchguard_callable": {"observation": guarded_result.state,
                                          "certainty": guarded_result.outcome_certainty,
                                          "effect_uncertain": guarded_result.effect_uncertain,
                                          "target_calls": guarded_fixture.calls,
                                          "reworded_guard": blocked.state,
                                          "unauthorized": unauthorized.state,
                                          "drift": "unsupported in callable lane"},
            },
        }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--datoad-checkout", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    args.output.write_text(json.dumps(asyncio.run(run(args.datoad_checkout)), indent=2) + "\n")


if __name__ == "__main__":
    main()
