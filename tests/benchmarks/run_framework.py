"""Provider-free matched Pydantic AI direct and guarded tool-call samples."""

from __future__ import annotations

import argparse
import asyncio
import json
import platform
import sqlite3
import tempfile
from importlib.metadata import version
from pathlib import Path
from time import perf_counter_ns
from typing import Any

from dispatchguard import HostContext, Runtime, ToolContract, _native
from dispatchguard.integrations.pydantic_ai import GuardedAgent
from pydantic_ai import Agent
from pydantic_ai.messages import ModelResponse, TextPart, ToolCallPart
from pydantic_ai.models.function import FunctionModel

from tests.benchmarks.fixture import ARGUMENTS, PRINCIPAL, TENANT, EffectFixture
from tests.benchmarks.run_callable import MANIFEST, _command, _sha256


async def run(samples: int, warmup: int) -> dict[str, Any]:
    direct_fixture = EffectFixture()
    guarded_fixture = EffectFixture()

    async def model(messages: Any, _info: Any) -> ModelResponse:
        if any(getattr(part, "part_kind", None) == "tool-return"
               for message in messages for part in message.parts):
            return ModelResponse(parts=[TextPart("done")])
        return ModelResponse(parts=[ToolCallPart(tool_name="effect", args=ARGUMENTS)])

    direct = Agent(FunctionModel(model))

    @direct.tool_plain
    def effect(amount: int) -> int:
        return direct_fixture.target(amount)

    with tempfile.TemporaryDirectory(prefix="dispatchguard-framework-bench-") as work:
        root = Path(work)
        key = root / "key"
        key.write_bytes(b"benchmark-only-key-32-bytes-000001")
        key.chmod(0o600)
        runtime = await Runtime.open(root / "journal.sqlite", "benchmark", key, set())
        runtime.register(
            ToolContract(id="effect", name="effect", source_type="PYTHON_CALLABLE",
                         source_id="effect:v1", contract_version="1", owner="benchmark",
                         input_schema={"type": "object", "properties": {
                             "amount": {"type": "integer"}}, "required": ["amount"],
                             "additionalProperties": False}, effect="WRITE",
                         failure_semantics="UNKNOWN"),
            guarded_fixture.target, allowed_principals={PRINCIPAL},
        )
        guarded = await GuardedAgent.create(
            runtime, ["effect"], lambda: HostContext(PRINCIPAL, "benchmark-agent", TENANT),
            FunctionModel(model),
        )
        rows: list[dict[str, Any]] = []
        for index in range(samples + warmup):
            start = perf_counter_ns()
            direct_result = await direct.run("go")
            direct_ns = perf_counter_ns() - start
            start = perf_counter_ns()
            guarded_result = await guarded.run("go")
            guarded_ns = perf_counter_ns() - start
            if direct_result.output != "done" or guarded_result.output != "done":
                raise AssertionError("framework model fixture did not complete")
            if index >= warmup:
                sample = index - warmup
                rows.extend([
                    {"lane": "pydantic_direct", "index": sample,
                     "elapsed_ns": direct_ns, "target_calls": direct_fixture.calls,
                     "observation": "done"},
                    {"lane": "pydantic_guarded", "index": sample,
                     "elapsed_ns": guarded_ns, "target_calls": guarded_fixture.calls,
                     "observation": "done"},
                ])
        return {
            "schema": 1, "kind": "framework_raw_samples",
            "environment": {"platform": platform.platform(), "machine": platform.machine(),
                            "python": platform.python_version(), "rustc": _command("rustc", "--version"),
                            "sqlite": sqlite3.sqlite_version,
                            "source_revision": _command("git", "rev-parse", "HEAD"),
                            "source_dirty": bool(_command("git", "status", "--porcelain")),
                            "extension_sha256": _sha256(Path(_native.__file__)),
                            "pydantic_ai_slim": version("pydantic-ai-slim")},
            "manifest": MANIFEST, "warmup": warmup, "samples_per_lane": samples,
            "fixture": {"arguments": ARGUMENTS, "model": "fixed FunctionModel tool call then done",
                        "fixture_sha256": _sha256(Path(__file__).parent / "fixture.py")},
            "rows": rows,
        }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--samples", type=int, default=100)
    parser.add_argument("--warmup", type=int, default=10)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.samples < 1 or args.warmup < 0:
        parser.error("samples must be positive and warmup nonnegative")
    args.output.write_text(json.dumps(asyncio.run(run(args.samples, args.warmup)), indent=2) + "\n")


if __name__ == "__main__":
    main()
