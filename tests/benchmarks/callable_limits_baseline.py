"""Reproducible local baseline for Phase 3 callable limit defaults.

This is a development-machine sample, not a release benchmark. Run with the
project's installed Python 3.11 wheel. It reports admission and output costs
under normal and 10x submitted load.
"""

from __future__ import annotations

import asyncio
import json
import platform
import statistics
import tempfile
import tracemalloc
from pathlib import Path
from time import perf_counter_ns, sleep

from dispatchguard import HostContext, Runtime, ToolContract


def percentile(values: list[float], fraction: float) -> float:
    ordered = sorted(values)
    return ordered[max(0, int(len(ordered) * fraction) - 1)]


def output_samples() -> None:
    for size in (1_024, 65_536, 262_144, 1_048_576):
        value = {"text": "x" * size}
        durations: list[float] = []
        lengths: list[int] = []
        tracemalloc.start()
        for _ in range(30):
            start = perf_counter_ns()
            encoded = json.dumps(value, ensure_ascii=False, allow_nan=False,
                                 separators=(",", ":")).encode("utf-8")
            durations.append((perf_counter_ns() - start) / 1_000_000)
            lengths.append(len(encoded))
        _, peak = tracemalloc.get_traced_memory()
        tracemalloc.stop()
        assert len(set(lengths)) == 1
        print(f"json input={size} bytes={lengths[0]} "
              f"p50={statistics.median(durations):.3f} ms "
              f"p95={percentile(durations, 0.95):.3f} ms "
              f"tracemalloc_peak={peak}")


async def invocation_samples() -> None:
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        key = root / "key"
        key.write_bytes(b"K" * 32)
        runtime = await Runtime.open(root / "journal.sqlite", "key-1", key, set())

        def target(value: int) -> int:
            sleep(0.01)
            return value

        runtime.register(
            ToolContract(
                id="sample", name="Sample", source_type="PYTHON_CALLABLE",
                source_id="sample", contract_version="1", owner="benchmark",
                input_schema=True, effect="READ_ONLY", failure_semantics="ATOMIC",
            ),
            target, allowed_principals={"alice"},
        )
        context = HostContext("alice", "agent", "tenant")
        for concurrency in (1, 4, 16, 64, 160):
            start = perf_counter_ns()
            tracemalloc.start()
            sample = {"running": True, "peak_tasks": 0, "peak_queue": 0}
            heartbeat: list[float] = []

            async def monitor(status: dict[str, int | bool] = sample,
                              samples: list[float] = heartbeat) -> None:
                expected = asyncio.get_running_loop().time()
                while status["running"]:
                    await asyncio.sleep(0.001)
                    actual = asyncio.get_running_loop().time()
                    samples.append(max(0.0, actual - expected - 0.001) * 1000)
                    expected = actual
                    status["peak_tasks"] = max(status["peak_tasks"], len(asyncio.all_tasks()))
                    status["peak_queue"] = max(status["peak_queue"], len(runtime._admission._waiting))

            observer = asyncio.create_task(monitor())
            try:
                results = await asyncio.gather(*(
                    runtime.invoke("sample", {"value": index}, context)
                    for index in range(concurrency)
                ))
            finally:
                sample["running"] = False
                await observer
            _, peak = tracemalloc.get_traced_memory()
            tracemalloc.stop()
            counts: dict[str, int] = {}
            for result in results:
                counts[result.state] = counts.get(result.state, 0) + 1
            elapsed = (perf_counter_ns() - start) / 1_000_000
            print(f"concurrency={concurrency} elapsed={elapsed:.3f} ms "
                  f"throughput={concurrency / (elapsed / 1000):.1f}/s "
                  f"states={counts} peak_queue={sample['peak_queue']} peak_tasks={sample['peak_tasks']} "
                  f"heartbeat_max={max(heartbeat, default=0):.3f} ms "
                  f"tracemalloc_peak={peak}")

        start = perf_counter_ns()
        sustained: dict[str, int] = {}
        for batch in range(10):
            results = await asyncio.gather(*(
                runtime.invoke("sample", {"value": batch * 16 + index}, context)
                for index in range(16)
            ))
            for result in results:
                sustained[result.state] = sustained.get(result.state, 0) + 1
        elapsed = (perf_counter_ns() - start) / 1_000_000
        print(f"sustained=10x16 elapsed={elapsed:.3f} ms "
              f"submitted_throughput={160 / (elapsed / 1000):.1f}/s states={sustained}")


if __name__ == "__main__":
    print(f"Python={platform.python_version()} platform={platform.platform()}")
    output_samples()
    asyncio.run(invocation_samples())
