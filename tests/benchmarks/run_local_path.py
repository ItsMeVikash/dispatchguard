"""Test-only PRD 15.3 local checks and resource measurements.

Requires a wheel built with the benchmark-probe feature. The probe returns
timings but never a permit; the effectful commit samples use the real core.
"""

from __future__ import annotations

import argparse
import asyncio
import hashlib
import json
import platform
import resource
import sqlite3
import subprocess
import tempfile
import tracemalloc
from pathlib import Path
from time import perf_counter_ns
from typing import Any

from dispatchguard import HostContext, Runtime, ToolContract, _native

from tests.benchmarks.run_callable import MANIFEST


def _rank(values: list[int], percentile: float) -> int:
    if not values:
        raise ValueError("no samples")
    import math

    return sorted(values)[math.ceil(percentile * len(values)) - 1]


def _summary(rows: list[dict[str, int]]) -> dict[str, dict[str, int]]:
    return {name: {"p50_ns": _rank([row[name] for row in rows], 0.5),
                   "p95_ns": _rank([row[name] for row in rows], 0.95)}
            for name in rows[0] if name != "index"}


def _command(*parts: str) -> str:
    return subprocess.run(parts, check=True, capture_output=True, text=True).stdout.strip()


async def run(samples: int, warmup: int, concurrent: int) -> dict[str, Any]:
    if not hasattr(_native, "benchmark_ffi_roundtrip") or not hasattr(
        _native.NativeRuntime, "benchmark_local_checks"
    ) or not hasattr(_native, "benchmark_contract_hashes"):
        raise RuntimeError("install the benchmark-probe feature wheel")
    with tempfile.TemporaryDirectory(prefix="dispatchguard-local-path-") as directory:
        root = Path(directory)
        key = root / "key"
        key.write_bytes(b"benchmark-only-key-32-bytes-000001")
        key.chmod(0o600)
        runtime = await Runtime.open(root / "journal.sqlite", "benchmark", key, set(),
                                     global_active_limit=8, per_tool_active_limit=8,
                                     preflight_workers=8)
        effect_count = 0

        def effect(amount: int) -> int:
            nonlocal effect_count
            effect_count += 1
            return amount

        for index in range(998):
            runtime.register(
                ToolContract(id=f"tool-{index}", name=f"Tool {index}",
                             source_type="PYTHON_CALLABLE", source_id=f"tool-{index}",
                             contract_version="1", owner="benchmark", input_schema=True,
                             effect="READ_ONLY"),
                effect, allowed_principals={"alice"},
            )
        runtime.register(
            ToolContract(id="effect", name="Effect", source_type="PYTHON_CALLABLE",
                         source_id="effect:v1", contract_version="1", owner="benchmark",
                         input_schema=True, effect="WRITE"),
            effect, allowed_principals={"alice"},
        )
        mcp_contract = {
            "id": "fixture/effect", "name": "effect", "source_type": "MCP",
            "source_id": "fixture-v1", "contract_version": "1", "owner": "benchmark",
            "input_schema": True, "effect": "WRITE", "failure_semantics": "UNKNOWN",
            "structural_extensions": {"mcp_server_id": "fixture", "routing_headers": []},
        }
        contract_bytes = json.dumps(mcp_contract, separators=(",", ":")).encode()
        hashes = runtime._native.register_mcp_contract(contract_bytes, ["alice"], [])
        runtime._native.configure_mcp_review("tenant", "fixture/effect", ["reviewer"],
                                             "REJECT", "REQUIRE_REVIEW", False)
        pin = (*hashes, "1")
        runtime._native.observe_mcp_contract("tenant", "fixture/effect", pin)
        if not runtime._native.review_mcp_contract("tenant", "fixture/effect",
                                                   "reviewer", None, pin):
            raise AssertionError("benchmark fixture was not reviewed")

        payload = b'{"amount":3}'
        check_rows: list[dict[str, int]] = []
        json_rows: list[dict[str, int]] = []
        ffi_rows: list[dict[str, int]] = []
        hash_rows: list[dict[str, int]] = []
        commit_rows: list[dict[str, int]] = []
        for index in range(warmup + samples):
            start = perf_counter_ns()
            encoded = json.dumps({"amount": 3}, separators=(",", ":")).encode()
            json_ns = perf_counter_ns() - start
            assert encoded == payload
            start = perf_counter_ns()
            assert _native.benchmark_ffi_roundtrip(index) == index
            ffi_ns = perf_counter_ns() - start
            start = perf_counter_ns()
            assert _native.benchmark_contract_hashes(contract_bytes) == hashes
            hash_ns = perf_counter_ns() - start
            start = perf_counter_ns()
            validation, drift, guard, policy, core_combined = (
                runtime._native.benchmark_local_checks(
                    "fixture/effect", payload, "probe-scope", "alice", "agent", "tenant"
                )
            )
            # The wrapper includes conversion, crossing, and GIL release.
            ffi_inclusive = perf_counter_ns() - start
            start = perf_counter_ns()
            permit = runtime._native.begin("effect", payload, f"commit-{index}",
                                           "alice", "agent", "tenant")
            begin_ns = perf_counter_ns() - start
            runtime._native.consume(permit)
            start = perf_counter_ns()
            runtime._native.finalize(permit, "SUCCEEDED")
            finalize_ns = perf_counter_ns() - start
            if index >= warmup:
                ordinal = index - warmup
                check_rows.append({"index": ordinal, "validation_ns": validation,
                                   "drift_ns": drift, "guard_ns": guard,
                                   "policy_ns": policy, "core_combined_ns": core_combined,
                                   "ffi_inclusive_combined_ns": ffi_inclusive})
                json_rows.append({"index": ordinal, "elapsed_ns": json_ns})
                ffi_rows.append({"index": ordinal, "elapsed_ns": ffi_ns})
                hash_rows.append({"index": ordinal, "elapsed_ns": hash_ns})
                commit_rows.append({"index": ordinal, "begin_ns": begin_ns,
                                    "finalize_ns": finalize_ns})

        host = HostContext("alice", "agent", "tenant")
        start = perf_counter_ns()
        tracemalloc.start()
        try:
            async def one() -> None:
                result = await runtime.invoke("effect", {"amount": 3}, host)
                if result.state != "SUCCEEDED":
                    raise AssertionError(f"concurrent fixture: {result.state} {result.reason_code}")

            for offset in range(0, concurrent, 4):
                await asyncio.gather(*(one() for _ in range(min(4, concurrent - offset))))
            _, peak_bytes = tracemalloc.get_traced_memory()
        finally:
            tracemalloc.stop()
        throughput_ns = perf_counter_ns() - start
        heartbeat_ns: list[int] = []

        async def heartbeat() -> None:
            for _ in range(100):
                start_tick = perf_counter_ns()
                await asyncio.sleep(0.001)
                heartbeat_ns.append(max(0, perf_counter_ns() - start_tick - 1_000_000))

        async def workload() -> None:
            for _ in range(100):
                result = await runtime.invoke("effect", {"amount": 3}, host)
                if result.state != "SUCCEEDED":
                    raise AssertionError(f"heartbeat fixture: {result.state} {result.reason_code}")

        await asyncio.gather(heartbeat(), workload())
        extension = Path(_native.__file__)
        return {
            "schema": 1, "kind": "local_path_raw_samples", "manifest": MANIFEST,
            "environment": {"platform": platform.platform(), "machine": platform.machine(),
                            "python": platform.python_version(), "rustc": _command("rustc", "--version"),
                            "sqlite": sqlite3.sqlite_version,
                            "source_revision": _command("git", "rev-parse", "HEAD"),
                            "source_dirty": bool(_command("git", "status", "--porcelain")),
                            "extension_sha256": hashlib.sha256(extension.read_bytes()).hexdigest(),
                            "build": "release benchmark-probe feature wheel",
                            "storage": "local SQLite WAL; separate durable commit samples"},
            "fixture": {"registered_tools": 1000, "reviewed_mcp_tools": 1,
                        "arguments": {"amount": 3}, "mcp_protocol": "fixture pin only; no network",
                        "concurrency": 4, "target_effects": effect_count},
            "warmup": warmup, "samples_per_lane": samples,
            "checks": check_rows, "json_serialization": json_rows,
            "ffi_crossing": ffi_rows, "fingerprint": hash_rows,
            "effectful_commit": commit_rows,
            "resource": {"concurrent_calls": concurrent, "wall_ns": throughput_ns,
                         "calls_per_second": concurrent * 1_000_000_000 / throughput_ns,
                         "peak_python_traced_bytes": peak_bytes,
                         "peak_process_rss_bytes": resource.getrusage(resource.RUSAGE_SELF).ru_maxrss,
                         "fingerprints_per_second": samples * 1_000_000_000 /
                         sum(row["elapsed_ns"] for row in hash_rows),
                         "heartbeat_excess_ns": heartbeat_ns},
            "summary": {"checks": _summary(check_rows),
                        "json_serialization": _summary(json_rows),
                        "ffi_crossing": _summary(ffi_rows),
                        "fingerprint": _summary(hash_rows),
                        "effectful_commit": _summary(commit_rows),
                        "heartbeat_excess_ns": {"p50_ns": _rank(heartbeat_ns, 0.5),
                                                "p95_ns": _rank(heartbeat_ns, 0.95)}},
        }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--samples", type=int, default=100)
    parser.add_argument("--warmup", type=int, default=10)
    parser.add_argument("--concurrent", type=int, default=1000)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.samples < 1 or args.warmup < 0 or args.concurrent < 1:
        parser.error("samples and concurrent must be positive; warmup must be nonnegative")
    args.output.write_text(json.dumps(asyncio.run(run(args.samples, args.warmup,
                                                      args.concurrent)), indent=2) + "\n")


if __name__ == "__main__":
    main()
