"""Official SDK v2 public-hook feasibility; run against the minimum and latest."""

from __future__ import annotations

import asyncio
import inspect
import json
from collections.abc import Mapping
from typing import Any

import pytest

pytest.importorskip("mcp")
httpx2 = pytest.importorskip("httpx2")
from mcp.client import Client
from mcp.client.streamable_http import streamable_http_client


def _reply(request: Any, result: Mapping[str, Any]) -> Any:
    body = json.loads(request.content)
    return httpx2.Response(
        200, json={"jsonrpc": "2.0", "id": body["id"], "result": dict(result)},
    )


def test_public_http_client_hook_gates_tool_request() -> None:
    async def scenario() -> None:
        seen: list[str] = []
        permit = False

        async def handler(request: Any) -> Any:
            nonlocal permit
            assert str(request.url) == "https://approved.example/mcp"
            body = json.loads(request.content)
            method = body["method"]
            seen.append(method)
            if method == "server/discover":
                return _reply(request, {
                    "resultType": "complete",
                    "supportedVersions": ["2026-07-28"],
                    "capabilities": {"tools": {}},
                    "ttlMs": 0, "cacheScope": "private",
                })
            if method == "tools/list":
                return _reply(request, {
                    "resultType": "complete",
                    "tools": [{"name": "probe", "inputSchema": {"type": "object"}}],
                    "ttlMs": 0, "cacheScope": "private",
                })
            if method == "tools/call":
                assert permit, "SDK sent a tool request before the permit gate"
                return _reply(request, {
                    "resultType": "complete",
                    "content": [{"type": "text", "text": "ok"}],
                    "isError": False,
                })
            raise AssertionError(f"unexpected SDK method {method}")

        async with httpx2.AsyncClient(
            transport=httpx2.MockTransport(handler),
            trust_env=False,
            follow_redirects=False,
        ) as http_client:
            transport = streamable_http_client(
                "https://approved.example/mcp", http_client=http_client,
            )
            async with Client(transport) as client:
                assert client.protocol_version == "2026-07-28"
                tools = await client.list_tools()
                assert [tool.name for tool in tools.tools] == ["probe"]
                assert "tools/call" not in seen
                permit = True
                result = await client.call_tool("probe", {})
                assert result.is_error is False
        assert seen == ["server/discover", "tools/list", "tools/call"]

    asyncio.run(scenario())


@pytest.mark.parametrize(
    "location",
    ["https://other.example/mcp", "https://approved.example/redirected"],
)
def test_response_hook_rejects_redirect_before_sdk_follows_it(
    location: str,
) -> None:
    async def scenario() -> None:
        seen: list[str] = []

        async def handler(request: Any) -> Any:
            seen.append(str(request.url))
            return httpx2.Response(
                307, headers={"location": location},
            )

        async def reject_redirect(response: Any) -> None:
            if 300 <= response.status_code < 400:
                raise RuntimeError("REDIRECT_REJECTED")

        async with httpx2.AsyncClient(
            transport=httpx2.MockTransport(handler),
            trust_env=False,
            follow_redirects=False,
            event_hooks={"response": [reject_redirect]},
        ) as http_client:
            transport = streamable_http_client(
                "https://approved.example/mcp", http_client=http_client,
            )
            with pytest.raises(Exception):  # noqa: B017 - SDK may wrap transport errors in an exception group
                async with Client(transport):
                    pass
        assert seen
        assert set(seen) == {"https://approved.example/mcp"}

    asyncio.run(scenario())


def test_public_http_transport_can_cap_tool_response_stream() -> None:
    capped: list[int] = []

    class CappedStream(httpx2.AsyncByteStream):
        def __init__(self, source: Any, limit: int) -> None:
            self.source = source
            self.limit = limit
            self.seen = 0

        async def __aiter__(self) -> Any:
            async for chunk in self.source:
                self.seen += len(chunk)
                if self.seen > self.limit:
                    capped.append(self.seen)
                    raise RuntimeError("WIRE_CAP")
                yield chunk

        async def aclose(self) -> None:
            await self.source.aclose()

    class CappingTransport(httpx2.AsyncBaseTransport):
        def __init__(self, handler: Any) -> None:
            self.inner = httpx2.MockTransport(handler)

        async def handle_async_request(self, request: Any) -> Any:
            response = await self.inner.handle_async_request(request)
            if json.loads(request.content)["method"] == "tools/call":
                response.stream = CappedStream(response.stream, 128)
            return response

        async def aclose(self) -> None:
            await self.inner.aclose()

    async def scenario() -> None:
        async def handler(request: Any) -> Any:
            method = json.loads(request.content)["method"]
            if method == "server/discover":
                return _reply(request, {
                    "resultType": "complete",
                    "supportedVersions": ["2026-07-28"],
                    "capabilities": {"tools": {}},
                    "ttlMs": 0, "cacheScope": "private",
                })
            if method == "tools/list":
                return _reply(request, {
                    "resultType": "complete",
                    "tools": [{"name": "probe", "inputSchema": {"type": "object"}}],
                    "ttlMs": 0, "cacheScope": "private",
                })
            if method == "tools/call":
                payload = {
                    "jsonrpc": "2.0", "id": json.loads(request.content)["id"],
                    "result": {
                    "resultType": "complete",
                    "content": [{"type": "text", "text": "x" * 2048}],
                    "isError": False,
                    },
                }

                class WireStream(httpx2.AsyncByteStream):
                    async def __aiter__(self) -> Any:
                        yield json.dumps(payload).encode()

                    async def aclose(self) -> None:
                        pass

                return httpx2.Response(
                    200, headers={"content-type": "application/json"},
                    stream=WireStream(),
                )
            raise AssertionError(method)

        async with httpx2.AsyncClient(
            transport=CappingTransport(handler), trust_env=False,
            follow_redirects=False,
        ) as http_client:
            transport = streamable_http_client(
                "https://approved.example/mcp", http_client=http_client,
            )
            with pytest.raises(Exception):  # noqa: B017 - SDK may wrap stream errors in an exception group
                async with Client(transport) as client:
                    await asyncio.wait_for(
                        client.call_tool("probe", {}), timeout=2,
                    )
        assert capped, "SDK bypassed the injected bounded response stream"

    asyncio.run(scenario())


def test_explicit_http_client_ignores_environment_proxy(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    assert "proxy" in inspect.signature(httpx2.AsyncClient).parameters
    monkeypatch.setenv("HTTPS_PROXY", "http://untrusted-proxy.invalid:8080")

    async def scenario() -> None:
        seen: list[str] = []

        async def handler(request: Any) -> Any:
            seen.append(str(request.url))
            return _reply(request, {
                "resultType": "complete", "supportedVersions": ["2026-07-28"],
                "capabilities": {"tools": {}}, "ttlMs": 0,
                "cacheScope": "private",
            })

        async with httpx2.AsyncClient(
            transport=httpx2.MockTransport(handler), trust_env=False,
            follow_redirects=False,
        ) as http_client, Client(streamable_http_client(
            "https://approved.example/mcp", http_client=http_client,
        )):
            pass
        assert seen == ["https://approved.example/mcp"]

    asyncio.run(scenario())


@pytest.mark.parametrize("post_byte", [False, True])
def test_public_transport_exposes_pre_or_post_byte_failure(
    post_byte: bool,
) -> None:
    events: list[str] = []

    class FailingStream(httpx2.AsyncByteStream):
        async def __aiter__(self) -> Any:
            events.append("response_byte")
            yield b'{"jsonrpc":'
            raise httpx2.ReadError("redacted probe")

        async def aclose(self) -> None:
            pass

    async def handler(request: Any) -> Any:
        method = json.loads(request.content)["method"]
        if method == "server/discover":
            return _reply(request, {
                "resultType": "complete", "supportedVersions": ["2026-07-28"],
                "capabilities": {"tools": {}}, "ttlMs": 0,
                "cacheScope": "private",
            })
        if method == "tools/call":
            if not post_byte:
                events.append("connect_error")
                raise httpx2.ConnectError("redacted probe")
            events.append("server_received_request")
            return httpx2.Response(
                200, headers={"content-type": "application/json"},
                stream=FailingStream(),
            )
        raise AssertionError(method)

    async def scenario() -> None:
        async with httpx2.AsyncClient(
            transport=httpx2.MockTransport(handler), trust_env=False,
            follow_redirects=False,
        ) as http_client:
            with pytest.raises(Exception):  # noqa: B017 - SDK may wrap transport errors in an exception group
                async with Client(streamable_http_client(
                    "https://approved.example/mcp", http_client=http_client,
                )) as client:
                    await asyncio.wait_for(client.call_tool("probe", {}), timeout=2)

    asyncio.run(scenario())
    if post_byte:
        assert events == ["server_received_request", "response_byte"]
    else:
        assert events == ["connect_error"]


def test_auto_negotiation_falls_back_only_for_legacy_server() -> None:
    async def scenario() -> None:
        seen: list[str] = []

        async def handler(request: Any) -> Any:
            body = json.loads(request.content)
            method = body["method"]
            seen.append(method)
            if method == "server/discover":
                return httpx2.Response(200, json={
                    "jsonrpc": "2.0", "id": body["id"],
                    "error": {"code": -32601, "message": "Method not found"},
                })
            if method == "initialize":
                return _reply(request, {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "legacy-probe", "version": "1"},
                })
            if method == "notifications/initialized":
                return httpx2.Response(202)
            raise AssertionError(method)

        async with httpx2.AsyncClient(
            transport=httpx2.MockTransport(handler), trust_env=False,
            follow_redirects=False,
        ) as http_client, Client(streamable_http_client(
            "https://approved.example/mcp", http_client=http_client,
        ), mode="auto") as client:
            assert client.protocol_version == "2025-06-18"
        assert seen[:2] == ["server/discover", "initialize"]

    asyncio.run(scenario())
