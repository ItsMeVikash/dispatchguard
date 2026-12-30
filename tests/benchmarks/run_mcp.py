"""Loopback-only official SDK and DispatchGuard MCP samples.

The pinned MCPHub source checkout must be installed and built before running.
"""

from __future__ import annotations

import argparse
import asyncio
import json
import os
import platform
import socket
import sqlite3
import subprocess
import tempfile
import time
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path
from time import perf_counter_ns
from typing import Any
from unittest.mock import patch

import httpx2
from dispatchguard import HostContext, Runtime, _native
from dispatchguard.adapters import mcp
from dispatchguard.context import McpServerConfig, McpToolPolicy
from mcp.client import Client
from mcp.client.streamable_http import streamable_http_client

from tests.benchmarks.fixture import ARGUMENTS
from tests.benchmarks.mcp_fixture import McpFixture, serve
from tests.benchmarks.run_callable import MANIFEST, _command, _sha256


@contextmanager
def _gateway(checkout: Path, endpoint: str, root: Path) -> Iterator[str]:
    revision = _command("git", "-C", str(checkout), "rev-parse", "HEAD")
    if revision != MANIFEST["comparators"]["mcphub"]["revision"]:
        raise ValueError("MCPHub checkout does not match the benchmark pin")
    if not (checkout / "dist/index.js").is_file():
        raise ValueError("pinned MCPHub backend must be built first")
    with socket.socket() as reservation:
        reservation.bind(("127.0.0.1", 0))
        port = reservation.getsockname()[1]
    settings = root / "mcphub-settings.json"
    settings.write_text(json.dumps({
        "mcpServers": {"fixture": {"type": "streamable-http", "url": endpoint,
                                   "owner": "admin"}},
        "systemConfig": {"routing": {"enableBearerAuth": False},
                         "network": {"allowedCidrs": ["127.0.0.1/32"]}},
    }))
    environment = os.environ | {
        "MCPHUB_SETTING_PATH": str(settings), "MCPHUB_HOST": "127.0.0.1",
        "PORT": str(port), "DISABLE_WEB": "true", "NODE_ENV": "production",
        "ADMIN_PASSWORD": "benchmark-only-password", "JWT_SECRET": "benchmark-only-secret",
    }
    process = subprocess.Popen(
        ["node", "dist/index.js"], cwd=checkout, env=environment,
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    try:
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            if process.poll() is not None:
                raise RuntimeError("MCPHub exited before its loopback endpoint was ready")
            try:
                with socket.create_connection(("127.0.0.1", port), timeout=0.1):
                    break
            except OSError:
                time.sleep(0.05)
        else:
            raise TimeoutError("MCPHub loopback endpoint did not start")
        yield f"http://127.0.0.1:{port}/mcp/fixture"
    finally:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)


async def run(samples: int, warmup: int, mcphub_checkout: Path) -> dict[str, Any]:
    fixture = McpFixture()
    with serve(fixture) as endpoint, tempfile.TemporaryDirectory(
        prefix="dispatchguard-mcp-bench-"
    ) as work:
        root = Path(work)
        key = root / "key"
        key.write_bytes(b"benchmark-only-key-32-bytes-000001")
        key.chmod(0o600)
        runtime = await Runtime.open(root / "journal.sqlite", "benchmark", key, set())
        config = McpServerConfig(
            "fixture", "benchmark-tenant", endpoint, "loopback-fixture-v1",
            frozenset({"alice"}), frozenset({"reviewer"}), dict,
            tool_policies={"effect": McpToolPolicy(effect="WRITE")},
            allow_legacy=False, development_profile=True,
        )
        original_validate = mcp.validate_endpoint

        def test_only_loopback(value: str, *, test_loopback: bool = False) -> str:
            return original_validate(value, test_loopback=True)

        # Production Runtime keeps HTTPS enforcement. The test patch changes only
        # the endpoint admission so both SDK paths reach the same local fixture.
        with patch.object(mcp, "validate_endpoint", test_only_loopback):
            if await runtime.register_mcp_server(config) != ("fixture/effect",):
                raise AssertionError("guarded MCP discovery differed")
            pin = runtime.observed_mcp_pin("fixture/effect")
            if pin is None or not await runtime.review(
                "fixture/effect", HostContext("reviewer", "host", "benchmark-tenant"),
                None, pin,
            ):
                raise AssertionError("guarded MCP pin review failed")
            rows: list[dict[str, Any]] = []
            with _gateway(mcphub_checkout, endpoint, root) as gateway_endpoint:
                async with httpx2.AsyncClient(trust_env=False, follow_redirects=False) as client:  # noqa: SIM117 - gateway starts first
                    async with Client(streamable_http_client(endpoint, http_client=client)) as direct, \
                            Client(streamable_http_client(gateway_endpoint, http_client=client)) as gateway:
                        await direct.list_tools()
                        if [tool.name for tool in (await gateway.list_tools()).tools] != ["effect"]:
                            raise AssertionError("gateway did not expose the matched tool")
                        for index in range(samples + warmup):
                            before = fixture.calls
                            start = perf_counter_ns()
                            direct_result = await direct.call_tool("effect", ARGUMENTS)
                            direct_ns = perf_counter_ns() - start
                            if direct_result.is_error or fixture.calls != before + 1:
                                raise AssertionError("direct MCP result or target count differed")
                            before = fixture.calls
                            start = perf_counter_ns()
                            guarded = await runtime.invoke(
                                "fixture/effect", ARGUMENTS,
                                HostContext("alice", "agent", "benchmark-tenant"),
                            )
                            guarded_ns = perf_counter_ns() - start
                            if guarded.state != "SUCCEEDED" or fixture.calls != before + 1:
                                raise AssertionError("guarded MCP result or target count differed")
                            before = fixture.calls
                            start = perf_counter_ns()
                            gateway_result = await gateway.call_tool("effect", ARGUMENTS)
                            gateway_ns = perf_counter_ns() - start
                            if gateway_result.is_error or fixture.calls != before + 1:
                                raise AssertionError("gateway MCP result or target count differed")
                            if index >= warmup:
                                sample = index - warmup
                                rows.extend([
                                    {"lane": "mcp_direct", "index": sample,
                                     "elapsed_ns": direct_ns, "target_calls": fixture.calls - 2,
                                     "observation": "SUCCEEDED"},
                                    {"lane": "mcp_guarded", "index": sample,
                                     "elapsed_ns": guarded_ns, "target_calls": fixture.calls - 1,
                                     "observation": guarded.state},
                                    {"lane": "mcphub_gateway", "index": sample,
                                     "elapsed_ns": gateway_ns, "target_calls": fixture.calls,
                                     "observation": "SUCCEEDED"},
                                ])
        return {
            "schema": 1, "kind": "mcp_raw_samples",
            "environment": {"platform": platform.platform(), "machine": platform.machine(),
                            "python": platform.python_version(), "rustc": _command("rustc", "--version"),
                            "node": _command("node", "--version"),
                            "pnpm": MANIFEST["comparators"]["mcphub"]["package_manager"],
                            "sqlite": sqlite3.sqlite_version,
                            "source_revision": _command("git", "rev-parse", "HEAD"),
                            "source_dirty": bool(_command("git", "status", "--porcelain")),
                            "extension_sha256": _sha256(Path(_native.__file__))},
            "manifest": MANIFEST, "warmup": warmup, "samples_per_lane": samples,
            "topology": {"direct": "official SDK -> loopback fixture",
                         "guarded": "Runtime -> official SDK -> loopback fixture",
                         "mcphub": "official SDK -> MCPHub /mcp/fixture -> loopback fixture",
                         "mcphub_revision": MANIFEST["comparators"]["mcphub"]["revision"],
                         "mcphub_auth": "disabled for bound loopback test only",
                         "mcphub_upstream_cidr": "127.0.0.1/32 explicit test allowlist"},
            "fixture": {"arguments": ARGUMENTS,
                        "fixture_sha256": _sha256(Path(__file__).parent / "mcp_fixture.py")},
            "rows": rows,
        }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--samples", type=int, default=100)
    parser.add_argument("--warmup", type=int, default=10)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--mcphub-checkout", type=Path, required=True)
    args = parser.parse_args()
    if args.samples < 1 or args.warmup < 0:
        parser.error("samples must be positive and warmup nonnegative")
    args.output.write_text(json.dumps(asyncio.run(run(args.samples, args.warmup,
                                                     args.mcphub_checkout)), indent=2) + "\n")


if __name__ == "__main__":
    main()
