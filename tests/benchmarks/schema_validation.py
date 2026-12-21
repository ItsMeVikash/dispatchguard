"""Local FR-004 validation timing with 1,000 registered callable contracts."""

from __future__ import annotations

import asyncio
import statistics
import tempfile
from pathlib import Path
from time import perf_counter_ns

from dispatchguard import HostContext, Runtime, ToolContract


async def measure() -> None:
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        key = root / "key"
        key.write_bytes(b"K" * 32)
        runtime = await Runtime.open(root / "journal.sqlite", "key-1", key, set())
        schema: dict[str, object] = {
            "type": "object", "properties": {
                "value": {"type": "integer", "minimum": 0},
                "label": {"type": "string", "maxLength": 256},
            }, "required": ["value", "label"],
        }
        for index in range(1_000):
            runtime.register(ToolContract(
                id=f"tool-{index}", name=f"Tool {index}", source_type="PYTHON_CALLABLE",
                source_id=f"tool-{index}", contract_version="1", owner="benchmark",
                input_schema=schema, effect="READ_ONLY", failure_semantics="ATOMIC",
            ), lambda value, label: (value, label), allowed_principals={"alice"})
        durations: list[float] = []
        for index in range(200):
            start = perf_counter_ns()
            result = await runtime.invoke(f"tool-{index}", {"value": index, "label": "x" * 64},
                                          HostContext("alice", "agent", "tenant"))
            assert result.state == "SUCCEEDED"
            durations.append((perf_counter_ns() - start) / 1_000_000)
        durations.sort()
        print(f"Python 3.11, 1000 tools, 200 calls, 64-char label: "
              f"p50={statistics.median(durations):.3f} ms p95={durations[189]:.3f} ms")


if __name__ == "__main__":
    asyncio.run(measure())
