"""Development-machine FR-005 latency and resource-bound sample."""

from __future__ import annotations

import asyncio
import statistics
import tempfile
from pathlib import Path
from time import perf_counter_ns

from dispatchguard import HostContext, Runtime, ToolContract


def percentile(samples: list[float], fraction: float) -> float:
    return sorted(samples)[max(0, int(len(samples) * fraction) - 1)]


async def measure() -> None:
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        key = root / "key"
        key.write_bytes(b"K" * 32)
        runtime = await Runtime.open(root / "journal.sqlite", "key-1", key, set())
        context = HostContext("alice", "agent", "tenant", {"source": "benchmark"})
        approver = HostContext("ops", "agent", "tenant")
        for name, policy in (
            ("allowlist", None),
            ("callback-allow", lambda *_: "ALLOW"),
            ("callback-approval", lambda *_: "REQUIRE_APPROVAL"),
        ):
            runtime.register(
                ToolContract(
                    id=name, name=name, source_type="PYTHON_CALLABLE", source_id=name,
                    contract_version="1", owner="benchmark", input_schema=True,
                    effect="READ_ONLY", failure_semantics="ATOMIC",
                ), lambda value: value, allowed_principals={"alice"},
                policy=policy, policy_version="v1" if policy else None,
                allowed_approvers={"tenant": {"ops"}} if policy else None,
            )
        for name in ("allowlist", "callback-allow", "callback-approval"):
            samples: list[float] = []
            for index in range(100):
                start = perf_counter_ns()
                result = await runtime.invoke(name, {"value": index}, context)
                if result.state == "AWAITING_APPROVAL":
                    token = await runtime.issue_approval(result.invocation_id, approver)
                    result = await runtime.resume(result.invocation_id, token,
                                                  {"value": index}, context)
                assert result.state == "SUCCEEDED"
                samples.append((perf_counter_ns() - start) / 1_000_000)
            print(f"{name}: p50={statistics.median(samples):.3f} ms "
                  f"p95={percentile(samples, 0.95):.3f} ms; 100 calls")


if __name__ == "__main__":
    asyncio.run(measure())
