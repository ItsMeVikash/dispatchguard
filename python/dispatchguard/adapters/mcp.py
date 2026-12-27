"""Official-SDK MCP HTTP transport with a trusted endpoint and finite wire cap."""

from __future__ import annotations

import json
from collections.abc import AsyncIterator, Mapping
from contextlib import asynccontextmanager
from typing import Any
from urllib.parse import urlsplit

import httpx2
from mcp.client import Client
from mcp.client.streamable_http import streamable_http_client
from mcp.shared.exceptions import MCPError


class McpTransportError(Exception):
    """A redacted local transport refusal; never include request content."""


class WireLimitExceeded(McpTransportError):
    """A response was stopped before the SDK could establish completion."""


def verified_protocol_code(error: BaseException) -> int | None:
    """Extract only an SDK-typed JSON-RPC code; discard untrusted message text."""
    if isinstance(error, MCPError):
        return error.error.code
    if isinstance(error, BaseExceptionGroup):
        codes = {code for nested in error.exceptions
                 if (code := verified_protocol_code(nested)) is not None}
        return next(iter(codes)) if len(codes) == 1 else None
    return None


def validate_credentials(credentials: Mapping[str, str]) -> dict[str, str]:
    if not isinstance(credentials, Mapping):
        raise McpTransportError("INVALID_CREDENTIAL")
    headers: dict[str, str] = {}
    forbidden = {"host", "content-length", "transfer-encoding", "connection",
                 "proxy-authorization", "proxy-connection"}
    token_characters = frozenset("!#$%&'*+-.^_`|~0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz")
    for key, value in credentials.items():
        if (not isinstance(key, str) or not isinstance(value, str)
                or not key or any(character not in token_characters for character in key)):
            raise McpTransportError("INVALID_CREDENTIAL")
        if (key.lower().startswith("mcp-") or key.lower() in forbidden
                or any(character in value for character in "\r\n")):
            raise McpTransportError("INVALID_CREDENTIAL")
        headers[key] = value
    return headers


def validate_endpoint(endpoint: str, *, test_loopback: bool = False) -> str:
    try:
        parsed = urlsplit(endpoint)
        port = parsed.port
    except ValueError:
        raise McpTransportError("INVALID_ENDPOINT") from None
    if parsed.username or parsed.password or parsed.fragment or not parsed.hostname:
        raise McpTransportError("INVALID_ENDPOINT")
    if parsed.scheme == "https":
        pass
    elif not (test_loopback and parsed.scheme == "http" and parsed.hostname in {
        "127.0.0.1", "::1", "localhost",
    }):
        raise McpTransportError("INVALID_ENDPOINT")
    if port is not None and not 1 <= port <= 65535:
        raise McpTransportError("INVALID_ENDPOINT")
    return endpoint


class _CappedStream(httpx2.AsyncByteStream):
    def __init__(self, source: Any, limit: int, owner: GuardedTransport) -> None:
        self._source = source
        self._limit = limit
        self._owner = owner

    async def __aiter__(self) -> AsyncIterator[bytes]:
        count = 0
        async for chunk in self._source:
            count += len(chunk)
            if count > self._limit:
                self._owner.wire_limit_exceeded = True
                raise WireLimitExceeded("WIRE_LIMIT_INCOMPLETE")
            yield chunk

    async def aclose(self) -> None:
        await self._source.aclose()


class GuardedTransport(httpx2.AsyncBaseTransport):
    """HTTP transport hook used by the official MCP SDK, never a protocol client."""

    def __init__(self, endpoint: str, wire_response_bytes: int, *,
                 proxy_url: str | None = None, test_loopback: bool = False,
                 inner: Any | None = None) -> None:
        self.endpoint = validate_endpoint(endpoint, test_loopback=test_loopback)
        if not 1 <= wire_response_bytes <= 67_108_864:
            raise McpTransportError("INVALID_WIRE_LIMIT")
        if proxy_url is not None:
            try:
                proxy = urlsplit(proxy_url)
                proxy_port = proxy.port
            except ValueError:
                raise McpTransportError("INVALID_PROXY") from None
            if (proxy.scheme not in {"http", "https"} or not proxy.hostname
                    or proxy.fragment or proxy.username or proxy.password
                    or (proxy_port is not None and not 1 <= proxy_port <= 65535)):
                raise McpTransportError("INVALID_PROXY")
        self._inner = inner or httpx2.AsyncHTTPTransport(proxy=proxy_url, trust_env=False)
        self._wire_response_bytes = wire_response_bytes
        self.permit_armed = False
        self.tool_request_seen = False
        self.wire_limit_exceeded = False
        self.tool_http_status: int | None = None
        self.blocked_reason: str | None = None
        self.delivery_header: tuple[str, str] | None = None
        self.mirrored_headers: dict[str, str] = {}

    def _block(self, reason: str) -> None:
        self.blocked_reason = reason
        raise McpTransportError(reason)

    async def handle_async_request(self, request: Any) -> Any:
        # Exact endpoint check protects credentials even if an SDK redirect or
        # session instruction attempts to change the URL.
        if str(request.url) != self.endpoint:
            self._block("ENDPOINT_REJECTED")
        try:
            method = json.loads(request.content).get("method")
        except (ValueError, AttributeError):
            self._block("MALFORMED_SDK_REQUEST")
        is_tool = method == "tools/call"
        if is_tool:
            if not self.permit_armed:
                self._block("PERMIT_REQUIRED")
            permitted = {name.lower() for name in self.mirrored_headers}
            if self.delivery_header is not None:
                permitted.add(self.delivery_header[0].lower())
            for name in request.headers:
                if name.lower().startswith("mcp-param-") and name.lower() not in permitted:
                    self._block("HEADER_REJECTED")
            for name, value in self.mirrored_headers.items():
                request.headers[name] = value
            if self.delivery_header is not None:
                name, value = self.delivery_header
                request.headers[name] = value
            self.tool_request_seen = True
        response = await self._inner.handle_async_request(request)
        if 300 <= response.status_code < 400:
            await response.aclose()
            self._block("REDIRECT_REJECTED")
        if is_tool:
            self.tool_http_status = response.status_code
            response.stream = _CappedStream(response.stream, self._wire_response_bytes, self)
        return response

    async def aclose(self) -> None:
        await self._inner.aclose()


@asynccontextmanager
async def sdk_client(endpoint: str, credentials: Mapping[str, str],
                     wire_response_bytes: int, *, allow_legacy: bool,
                     proxy_url: str | None = None,
                     test_loopback: bool = False,
                     inner: Any | None = None) -> AsyncIterator[tuple[Any, GuardedTransport]]:
    guard = GuardedTransport(endpoint, wire_response_bytes, proxy_url=proxy_url,
                             test_loopback=test_loopback, inner=inner)
    headers = validate_credentials(credentials)
    async with httpx2.AsyncClient(transport=guard, headers=headers,
                                  trust_env=False, follow_redirects=False) as http_client:
        transport = streamable_http_client(endpoint, http_client=http_client)
        mode = "auto" if allow_legacy else "2026-07-28"
        async with Client(transport, mode=mode) as client:
            if guard.blocked_reason is not None:
                raise McpTransportError(guard.blocked_reason)
            yield client, guard
