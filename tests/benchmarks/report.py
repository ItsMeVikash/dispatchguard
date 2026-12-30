"""Derive a callable lane summary only from complete raw samples."""

from __future__ import annotations

import argparse
import json
import math
from pathlib import Path
from typing import Any

CALLABLE_LANES = ("python_reference", "dataoad_sqlite", "dispatchguard_callable")
FRAMEWORK_LANES = ("pydantic_direct", "pydantic_guarded")
MCP_LANES = ("mcp_direct", "mcp_guarded", "mcphub_gateway")


def summarize(raw: dict[str, Any]) -> dict[str, Any]:
    kind = raw.get("kind")
    if raw.get("schema") != 1 or kind not in (
        "callable_raw_samples", "framework_raw_samples", "mcp_raw_samples"
    ):
        raise ValueError("unsupported raw benchmark schema")
    lanes = (CALLABLE_LANES if kind == "callable_raw_samples" else
             FRAMEWORK_LANES if kind == "framework_raw_samples" else MCP_LANES)
    count = raw.get("samples_per_lane")
    if not isinstance(count, int) or count < 1:
        raise ValueError("missing sample count")
    rows = raw.get("rows")
    if not isinstance(rows, list) or len(rows) != count * len(lanes):
        raise ValueError("incomplete benchmark matrix")
    metrics: dict[str, dict[str, float | int]] = {}
    for lane in lanes:
        lane_rows = [row for row in rows if row.get("lane") == lane]
        if sorted(row.get("index") for row in lane_rows) != list(range(count)):
            raise ValueError(f"missing or duplicate samples for {lane}")
        if any(not isinstance(row.get("elapsed_ns"), int)
               or row["elapsed_ns"] < 0 for row in lane_rows):
            raise ValueError(f"invalid latency sample for {lane}")
        expected = ("done" if kind == "framework_raw_samples" else
                    "SUCCEEDED" if kind == "mcp_raw_samples" or
                    lane == "dispatchguard_callable" else "CONFIRMED")
        if any(row.get("observation") != expected for row in lane_rows):
            raise ValueError(f"non-equivalent result in {lane}")
        values = sorted(row["elapsed_ns"] for row in lane_rows)
        metrics[lane] = {
            "samples": count,
            "p50_ns": values[math.ceil(0.50 * count) - 1],
            "p95_ns": values[math.ceil(0.95 * count) - 1],
        }
    return {"schema": 1, "kind": kind.replace("raw_samples", "summary"),
            "method": "nearest-rank",
            "environment": raw.get("environment"), "fixture": raw.get("fixture"),
            "metrics": metrics,
            "limitations": ([
                "Python reference has no durable journal, policy, or replay guard",
                "Dataoad uses action receipts and its own safety model; feature parity is not claimed",
                "This callable lane does not establish the PRD 15.3 local-check ceiling",
            ] if kind == "callable_raw_samples" else [
                "Provider-free FunctionModel calls do not measure a real model or network",
                "Direct Pydantic tool calls do not have DispatchGuard's policy, journal, or guard",
                "This framework lane does not establish the PRD 15.3 local-check ceiling",
            ] if kind == "framework_raw_samples" else [
                "MCPHub adds a gateway hop and uses loopback-only auth-disabled test settings",
                "Direct SDK and guarded SDK paths use a test-only loopback endpoint admission patch",
                "The direct SDK path has no DispatchGuard policy, journal, or guard",
            ])}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("raw", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    args.output.write_text(json.dumps(summarize(json.loads(args.raw.read_text())),
                                      indent=2) + "\n")


if __name__ == "__main__":
    main()
