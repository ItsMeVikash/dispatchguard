"""Matched loopback MCP fixture through official SDK and DispatchGuard SDK path."""

from __future__ import annotations

import asyncio
import socket
from pathlib import Path
from unittest.mock import patch

import httpx2
import pytest
from dispatchguard import HostContext, Runtime
from dispatchguard.adapters import mcp
from dispatchguard.context import McpServerConfig, McpToolPolicy
from mcp.client import Client
from mcp.client.streamable_http import streamable_http_client

from tests.benchmarks.mcp_fixture import McpFixture, serve


def test_direct_and_guarded_sdk_paths(tmp_path: Path) -> None:
    with socket.socket() as probe:
        try:
            probe.bind(("127.0.0.1", 0))
        except PermissionError:
            pytest.skip("local socket binding is blocked in this sandbox")
    fixture = McpFixture()
    with serve(fixture) as endpoint:
        async def scenario() -> None:
            async with httpx2.AsyncClient(trust_env=False, follow_redirects=False) as http_client:
                transport = streamable_http_client(endpoint, http_client=http_client)
                async with Client(transport) as client:
                    assert [tool.name for tool in (await client.list_tools()).tools] == ["effect"]
                    direct = await client.call_tool("effect", {"amount": 3})
                    assert direct.is_error is False
            key = tmp_path / "key"
            key.write_bytes(b"benchmark-only-key-32-bytes-000001")
            key.chmod(0o600)
            runtime = await Runtime.open(tmp_path / "journal.sqlite", "benchmark", key, set())
            config = McpServerConfig(
                "fixture", "benchmark-tenant", endpoint, "loopback-fixture-v1",
                frozenset({"alice"}), frozenset({"reviewer"}), dict,
                tool_policies={"effect": McpToolPolicy(effect="WRITE")},
                allow_legacy=False, development_profile=True,
            )
            original_validate = mcp.validate_endpoint

            def test_only_loopback(value: str, *, test_loopback: bool = False) -> str:
                return original_validate(value, test_loopback=True)

            with patch.object(mcp, "validate_endpoint", test_only_loopback):
                assert await runtime.register_mcp_server(config) == ("fixture/effect",)
            pin = runtime.observed_mcp_pin("fixture/effect")
            assert pin is not None
            assert await runtime.review("fixture/effect",
                                        HostContext("reviewer", "host", "benchmark-tenant"),
                                        None, pin)
            with patch.object(mcp, "validate_endpoint", test_only_loopback):
                guarded = await runtime.invoke("fixture/effect", {"amount": 3},
                                               HostContext("alice", "agent", "benchmark-tenant"))
            assert guarded.state == "SUCCEEDED"
            with patch.object(mcp, "validate_endpoint", test_only_loopback):
                denied = await runtime.invoke("fixture/effect", {"amount": 3},
                                              HostContext("attacker", "agent", "benchmark-tenant"))
            assert denied.state == "DENIED" and fixture.calls == 2
            fixture.schema_version = 2
            with patch.object(mcp, "validate_endpoint", test_only_loopback):
                drifted = await runtime.invoke("fixture/effect", {"amount": 3},
                                               HostContext("alice", "agent", "benchmark-tenant"))
            assert drifted.state == "FAILED_PRE_DISPATCH"
            assert drifted.reason_code == "PROVEN_LOCAL"
            assert drifted.outcome_certainty == "CONFIRMED_NO_EFFECT"
            assert fixture.calls == 2

        asyncio.run(scenario())
    assert fixture.calls == 2 and fixture.effects == 6
