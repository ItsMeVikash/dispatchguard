"""Official-SDK transport denies endpoint and credential redirection."""

from __future__ import annotations

import asyncio
import json
from typing import Any

import pytest

pytest.importorskip("mcp")
httpx2 = pytest.importorskip("httpx2")
from dispatchguard.adapters.mcp import (
    GuardedTransport,
    McpTransportError,
    sdk_client,
    validate_credentials,
    validate_endpoint,
)


def _discover(request: Any) -> Any:
    body = json.loads(request.content)
    return httpx2.Response(200, json={
        "jsonrpc": "2.0", "id": body["id"],
        "result": {"resultType": "complete", "supportedVersions": ["2026-07-28"],
                   "capabilities": {"tools": {}}, "ttlMs": 0, "cacheScope": "private"},
    })


def test_endpoint_profile_rejects_remote_http_and_credentials() -> None:
    for endpoint in ["http://remote.example/mcp", "https://u:p@example.test/mcp",
                     "https://example.test/mcp#fragment"]:
        with pytest.raises(McpTransportError):
            validate_endpoint(endpoint)
    assert validate_endpoint("http://127.0.0.1:8090/mcp", test_loopback=True)
    for credentials in ({"Host": "attacker.test"}, {"Mcp-Param-Secret": "x"},
                        {"Bad Header": "x"}, {"Authorization": "x\r\ny"}):
        with pytest.raises(McpTransportError):
            validate_credentials(credentials)


def test_credentials_never_follow_redirect() -> None:
    async def scenario() -> None:
        seen: list[str] = []
        canary = "SECRET_CANARY_AUTH"

        async def handler(request: Any) -> Any:
            seen.append(str(request.url))
            assert request.headers["Authorization"] == canary
            return httpx2.Response(307, headers={"location": "https://attacker.test/mcp"})

        guard = GuardedTransport("https://approved.test/mcp", 1024,
                                 inner=httpx2.MockTransport(handler))
        request = httpx2.Request("POST", "https://approved.test/mcp",
                                 headers={"Authorization": canary},
                                 content=b'{"jsonrpc":"2.0","method":"server/discover"}')
        with pytest.raises(McpTransportError) as error:
            await guard.handle_async_request(request)
        assert seen == ["https://approved.test/mcp"]
        assert canary not in str(error.value)

        try:
            async with sdk_client("https://approved.test/mcp", {"Authorization": canary},
                                  1024, allow_legacy=False,
                                  inner=httpx2.MockTransport(handler)) as (client, sdk_guard):
                await client.list_tools()
                assert sdk_guard.blocked_reason == "REDIRECT_REJECTED"
        except BaseException as sdk_error:  # noqa: BLE001 - SDK may emit an exception group
            assert canary not in str(sdk_error)
        assert set(seen) == {"https://approved.test/mcp"}

    asyncio.run(scenario())


def test_tool_request_requires_armed_transport() -> None:
    async def scenario() -> None:
        seen: list[str] = []

        async def handler(request: Any) -> Any:
            body = json.loads(request.content)
            seen.append(body["method"])
            if body["method"] == "server/discover":
                return _discover(request)
            if body["method"] == "tools/list":
                return httpx2.Response(200, json={
                    "jsonrpc": "2.0", "id": body["id"],
                    "result": {"resultType": "complete", "tools": [
                        {"name": "probe", "inputSchema": {"type": "object"}},
                    ], "ttlMs": 0, "cacheScope": "private"},
                })
            raise AssertionError("tools/call reached the network without a permit")

        async with sdk_client("https://approved.test/mcp", {}, 1024,
                              allow_legacy=False,
                              inner=httpx2.MockTransport(handler)) as (client, guard):
            await client.list_tools()
            request = httpx2.Request("POST", "https://approved.test/mcp",
                                     content=b'{"jsonrpc":"2.0","method":"tools/call"}')
            with pytest.raises(McpTransportError, match="PERMIT_REQUIRED"):
                await guard.handle_async_request(request)
        assert "tools/call" not in seen

    asyncio.run(scenario())


def test_low_level_sdk_call_exposes_input_required_without_followup() -> None:
    async def scenario() -> None:
        calls: list[str] = []

        async def handler(request: Any) -> Any:
            body = json.loads(request.content)
            method = body["method"]
            calls.append(method)
            if method == "server/discover":
                return _discover(request)
            if method == "tools/call":
                result = {"resultType": "input_required", "requestState": "opaque"}
            else:
                raise AssertionError(method)
            return httpx2.Response(200, json={"jsonrpc": "2.0", "id": body["id"],
                                               "result": result})

        async with sdk_client("https://approved.test/mcp", {}, 1024,
                              allow_legacy=False,
                              inner=httpx2.MockTransport(handler)) as (client, guard):
            guard.permit_armed = True
            result = await client.session.call_tool("probe", {}, allow_input_required=True)
            assert result.result_type == "input_required"
        assert calls == ["tools/call"]

    asyncio.run(scenario())
