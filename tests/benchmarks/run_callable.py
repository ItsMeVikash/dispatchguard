"""Test-only matched local callable samples; no production module imports this file."""

from __future__ import annotations

import argparse
import asyncio
import hashlib
import json
import platform
import sqlite3
import subprocess
import sys
import tempfile
from importlib.metadata import version
from pathlib import Path
from time import perf_counter_ns
from typing import Any

from dispatchguard import HostContext, Runtime, ToolContract, _native

from reference.execution_baseline import execute_once
from tests.benchmarks.fixture import ARGUMENTS, PRINCIPAL, TENANT, EffectFixture

MANIFEST = json.loads((Path(__file__).parent / "comparators.json").read_text())


def _sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def _command(*args: str) -> str:
    return subprocess.run(args, check=True, capture_output=True, text=True).stdout.strip()


def _checked_datoad(path: Path) -> Any:
    revision = subprocess.run(
        ["git", "-C", str(path), "rev-parse", "HEAD"],
        check=True, capture_output=True, text=True,
    ).stdout.strip()
    if revision != MANIFEST["comparators"]["dataoad"]["revision"]:
        raise ValueError("Dataoad checkout does not match the benchmark pin")
    sys.path.insert(0, str(path))
    import dataoad
    return dataoad


def _record(lane: str, index: int, elapsed_ns: int, fixture: EffectFixture,
            observed: str) -> dict[str, Any]:
    return {"lane": lane, "index": index, "elapsed_ns": elapsed_ns,
            "target_calls": fixture.calls, "effects": fixture.effects,
            "observation": observed}


async def run(datoad_checkout: Path, samples: int, warmup: int) -> dict[str, Any]:
    dataoad = _checked_datoad(datoad_checkout)
    with tempfile.TemporaryDirectory(prefix="dispatchguard-callable-bench-") as work:
        root = Path(work)
        key = root / "key"
        key.write_bytes(b"benchmark-only-key-32-bytes-000001")
        key.chmod(0o600)
        runtime = await Runtime.open(root / "dispatchguard.sqlite", "benchmark-key", key, set())
        dispatch_fixture = EffectFixture()
        runtime.register(
            ToolContract(id="effect", name="Effect", source_type="PYTHON_CALLABLE",
                         source_id="effect:v1", contract_version="1", owner="benchmark",
                         input_schema={"type": "object", "properties": {
                             "amount": {"type": "integer"}}, "required": ["amount"],
                             "additionalProperties": False}, effect="WRITE",
                         failure_semantics="UNKNOWN"),
            dispatch_fixture.target, allowed_principals={PRINCIPAL},
        )
        dataoad_fixture = EffectFixture()
        dataoad_runner = dataoad.ActionRunner(dataoad.SQLiteLedger(root / "dataoad.sqlite"))
        reference_fixture = EffectFixture()
        rows: list[dict[str, Any]] = []
        for index in range(warmup + samples):
            start = perf_counter_ns()
            baseline = execute_once(reference_fixture.target, ARGUMENTS)
            reference_ns = perf_counter_ns() - start
            start = perf_counter_ns()
            dataoad_result = await dataoad_runner.execute(
                "effect", lambda: dataoad_fixture.target(**ARGUMENTS),
                request=ARGUMENTS, idempotency_key=f"sample-{index}", risk="financial",
            )
            dataoad_ns = perf_counter_ns() - start
            start = perf_counter_ns()
            guarded = await runtime.invoke(
                "effect", ARGUMENTS, HostContext(PRINCIPAL, "benchmark-agent", TENANT,
                                                  intent_id=f"sample-{index}"),
            )
            guarded_ns = perf_counter_ns() - start
            if baseline.status != "CONFIRMED" or dataoad_result.status.value != "CONFIRMED":
                raise AssertionError("callable baseline did not confirm the matched effect")
            if guarded.state != "SUCCEEDED":
                raise AssertionError("DispatchGuard did not confirm the matched effect")
            if index >= warmup:
                sample = index - warmup
                rows.extend([
                    _record("python_reference", sample, reference_ns, reference_fixture,
                            baseline.status),
                    _record("dataoad_sqlite", sample, dataoad_ns, dataoad_fixture,
                            dataoad_result.status.value),
                    _record("dispatchguard_callable", sample, guarded_ns, dispatch_fixture,
                            guarded.state),
                ])
        return {
            "schema": 1, "kind": "callable_raw_samples",
            "environment": {"platform": platform.platform(), "machine": platform.machine(),
                            "python": platform.python_version(), "rustc": _command("rustc", "--version"),
                            "sqlite": sqlite3.sqlite_version,
                            "source_revision": _command("git", "rev-parse", "HEAD"),
                            "source_dirty": bool(_command("git", "status", "--porcelain")),
                            "extension_sha256": _sha256(Path(_native.__file__)),
                            "mcp": version("mcp"),
                            "pydantic_ai_slim": version("pydantic-ai-slim")},
            "manifest": MANIFEST, "warmup": warmup, "samples_per_lane": samples,
            "fixture": {"arguments": ARGUMENTS, "effect": "increment by amount",
                        "fixture_sha256": _sha256(Path(__file__).parent / "fixture.py"),
                        "manifest_sha256": _sha256(Path(__file__).parent / "comparators.json"),
                        "storage": "separate local SQLite files for durable lanes"},
            "rows": rows,
        }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--datoad-checkout", type=Path, required=True)
    parser.add_argument("--samples", type=int, default=100)
    parser.add_argument("--warmup", type=int, default=10)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.samples < 1 or args.warmup < 0:
        parser.error("samples must be positive and warmup nonnegative")
    result = asyncio.run(run(args.datoad_checkout, args.samples, args.warmup))
    args.output.write_text(json.dumps(result, indent=2) + "\n")


if __name__ == "__main__":
    main()
