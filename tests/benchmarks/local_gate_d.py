"""Local FFI-inclusive walking-skeleton timing; run after maturin develop."""

from __future__ import annotations

import asyncio
import json
import statistics
import tempfile
from pathlib import Path
from time import perf_counter, perf_counter_ns

from dispatchguard import HostContext, Runtime, ToolContract


def p95(samples: list[float]) -> float:
    return sorted(samples)[int(len(samples) * 0.95) - 1]


async def measure() -> None:
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        key = root / "key"
        key.write_bytes(b"K" * 32)
        runtime = await Runtime.open(root / "journal.sqlite", "key-1", key, set())
        for index in range(1000):
            runtime.register(
                ToolContract(
                    id=f"tool-{index}", name=f"Tool {index}",
                    source_type="PYTHON_CALLABLE", source_id=f"tool-{index}",
                    contract_version="1", owner="benchmark", input_schema=True,
                    effect="READ_ONLY", failure_semantics="ATOMIC",
                    scope_key_fn_identifier="scope:v1",
                ), lambda value: value, allowed_principals={"alice"},
                scope_key=lambda _: "scope",
            )
        durations: list[float] = []
        for index in range(200):
            start = perf_counter_ns()
            result = await runtime.invoke(
                f"tool-{index % 1000}", {"value": index},
                HostContext("alice", "agent", "tenant"),
            )
            durations.append((perf_counter_ns() - start) / 1_000_000)
            assert result.state == "SUCCEEDED"
        print(f"FFI-inclusive invoke p50={statistics.median(durations):.3f} ms "
              f"p95={p95(durations):.3f} ms (200 calls, 1000 registered tools)")
        begin_ms: list[float] = []
        final_ms: list[float] = []
        for index in range(200):
            payload = json.dumps({"value": index}).encode()
            start = perf_counter_ns()
            permit = runtime._native.begin("tool-0", payload, f"direct-{index}",
                                           "alice", "agent", "tenant")
            begin_ms.append((perf_counter_ns() - start) / 1_000_000)
            runtime._native.consume(permit)
            start = perf_counter_ns()
            runtime._native.finalize(permit, "SUCCEEDED")
            final_ms.append((perf_counter_ns() - start) / 1_000_000)
        print(f"native begin incl. DISPATCHING commit p95={p95(begin_ms):.3f} ms; "
              f"final commit p95={p95(final_ms):.3f} ms")
        stalls: list[float] = []

        async def heartbeat() -> None:
            for _ in range(100):
                start = perf_counter()
                await asyncio.sleep(0.001)
                stalls.append(max(0.0, (perf_counter() - start) * 1000 - 1.0))

        async def workload() -> None:
            for index in range(100):
                result = await runtime.invoke(
                    "tool-0", {"value": index},
                    HostContext("alice", "agent", "tenant"),
                )
                assert result.state == "SUCCEEDED"

        await asyncio.gather(heartbeat(), workload())
        print(f"event-loop 1 ms heartbeat excess delay p95={p95(stalls):.3f} ms "
              f"max={max(stalls):.3f} ms (100 ticks alongside 100 invokes)")


if __name__ == "__main__":
    asyncio.run(measure())
