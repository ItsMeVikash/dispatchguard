"""The loopback fixture counts one effect and exposes a reviewed definition."""

from __future__ import annotations

import json
import socket
from urllib.request import Request, urlopen

import pytest

from tests.benchmarks.mcp_fixture import McpFixture, serve


def test_loopback_fixture_definition_and_effect() -> None:
    with socket.socket() as probe:
        try:
            probe.bind(("127.0.0.1", 0))
        except PermissionError:
            pytest.skip("local socket binding is blocked in this sandbox")
    fixture = McpFixture()
    with serve(fixture) as endpoint:
        for method, params in (("tools/list", {}),
                               ("tools/call", {"name": "effect", "arguments": {"amount": 3}})):
            body = json.dumps({"jsonrpc": "2.0", "id": 1,
                               "method": method, "params": params}).encode()
            with urlopen(Request(endpoint, body, {"Content-Type": "application/json"}),
                         timeout=2) as response:
                result = json.load(response)
            assert result["id"] == 1
    assert fixture.calls == 1 and fixture.effects == 3
