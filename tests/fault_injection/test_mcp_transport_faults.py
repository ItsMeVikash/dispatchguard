"""A transport cut after a possible MCP request write remains unknown."""

from __future__ import annotations

import asyncio
import json
from contextlib import asynccontextmanager
from pathlib import Path
from types import SimpleNamespace
from typing import Any

import httpx2
import pytest
from dispatchguard import HostContext, Runtime, _native
from dispatchguard.context import McpServerConfig, McpToolPolicy


@pytest.mark.parametrize("allow_legacy", [False, True])
@pytest.mark.parametrize("failure_mode", ["cut", "http_401", "protocol_header_mismatch"])
def test_transport_evidence_preserves_certainty_and_guard(
    tmp_path: Path, monkeypatch: Any, allow_legacy: bool, failure_mode: str,
) -> None:
    from dispatchguard.adapters import mcp

    tool_calls = [0]

    async def handler(request: Any) -> Any:
        body = json.loads(request.content)
        method = body["method"]
        if method == "server/discover":
            if allow_legacy:
                return httpx2.Response(200, json={"jsonrpc": "2.0", "id": body["id"],
                    "error": {"code": -32601, "message": "Method not found"}})
            result = {"resultType": "complete", "supportedVersions": ["2026-07-28"],
                      "capabilities": {"tools": {}}, "ttlMs": 0, "cacheScope": "private"}
        elif method == "initialize":
            result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                      "serverInfo": {"name": "legacy", "version": "1"}}
        elif method == "notifications/initialized":
            return httpx2.Response(202)
        elif method == "tools/list":
            result = {"tools": [{"name": "probe", "inputSchema": {"type": "object"}}]}
            if not allow_legacy:
                result.update({"resultType": "complete", "ttlMs": 0, "cacheScope": "private"})
        elif method == "tools/call":
            tool_calls[0] += 1
            if failure_mode == "cut":
                raise httpx2.ReadError("REMOTE_SECRET_CANARY", request=request)
            if failure_mode == "http_401":
                return httpx2.Response(401, json={"error": "REMOTE_SECRET_CANARY"})
            return httpx2.Response(200, json={"jsonrpc": "2.0", "id": body["id"],
                "error": {"code": -32020, "message": "REMOTE_SECRET_CANARY"}})
        else:
            raise AssertionError(method)
        return httpx2.Response(200, json={"jsonrpc": "2.0", "id": body["id"], "result": result})

    original = mcp.sdk_client

    @asynccontextmanager
    async def client_with_mock(*args: Any, **kwargs: Any) -> Any:
        async with original(*args, **kwargs, inner=httpx2.MockTransport(handler)) as session:
            yield session

    monkeypatch.setattr(mcp, "sdk_client", client_with_mock)
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"})
    config = McpServerConfig("server", "tenant", "https://server.example/mcp", "target-v1",
        frozenset({"alice"}), frozenset({"reviewer"}), dict,
        allow_legacy=allow_legacy,
        tool_policies={"probe": McpToolPolicy(effect="WRITE")})

    async def scenario() -> None:
        await runtime.register_mcp_server(config)
        caller = HostContext("alice", "agent", "tenant")
        denied = await runtime.invoke("server/probe", {}, caller)
        assert denied.state == "DENIED" and tool_calls == [0]
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        reviewer = HostContext("reviewer", "host", "tenant")
        assert await runtime.review("server/probe", reviewer, None, pin)
        result = await runtime.invoke("server/probe", {}, caller)
        if failure_mode == "cut":
            assert result.state == "UNKNOWN_AFTER_DISPATCH" and result.unknown
            assert result.retry_decision == "DENY_RETRY"
            assert result.outcome_certainty == "UNKNOWN"
        else:
            assert result.state == "FAILED_PRE_DISPATCH" and not result.unknown
            assert result.reason_code == "SERVER_REJECTED"
            assert result.evidence == "SERVER_REJECTED"
            assert result.outcome_certainty == "CONFIRMED_NO_EFFECT"
        assert "REMOTE_SECRET_CANARY" not in str(result.audit_event)
        again = await runtime.invoke("server/probe", {}, caller)
        if failure_mode == "cut":
            assert again.state == "DENIED" and tool_calls == [1]
        else:
            assert again.state == "FAILED_PRE_DISPATCH" and tool_calls == [2]

    asyncio.run(scenario())


@pytest.mark.parametrize("failure_point", ["dispatch:before-commit", "finalize:before-commit"])
def test_mcp_audit_commit_failure_preserves_dispatch_boundary(
    tmp_path: Path, monkeypatch: Any, failure_point: str,
) -> None:
    if not hasattr(_native.NativeRuntime, "inject_panic_before"):
        pytest.skip("requires the fault-injection binding feature")
    from dispatchguard.adapters import mcp

    calls = [0]

    class Client:
        protocol_version = "2026-07-28"

        @property
        def session(self) -> Client:
            return self

        async def list_tools(self, **_kwargs: Any) -> Any:
            class Tool:
                name = "probe"

                def model_dump(self, **_options: Any) -> dict[str, Any]:
                    return {"name": "probe", "inputSchema": {"type": "object"}}

            return SimpleNamespace(tools=[Tool()])

        async def call_tool(self, _name: str, _arguments: dict[str, Any], **_kwargs: Any) -> Any:
            calls[0] += 1
            return SimpleNamespace(result_type="complete", is_error=False,
                model_dump=lambda **_options: {"content": [{"type": "text", "text": "ok"}]})

    @asynccontextmanager
    async def fake_client(*_args: Any, **_kwargs: Any) -> Any:
        guard = SimpleNamespace(blocked_reason=None, permit_armed=False,
                                delivery_header=None, tool_request_seen=False)
        yield Client(), guard

    monkeypatch.setattr(mcp, "sdk_client", fake_client)
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"})
    config = McpServerConfig("server", "tenant", "https://server.example/mcp", "target-v1",
        frozenset({"alice"}), frozenset({"reviewer"}), dict,
        tool_policies={"probe": McpToolPolicy(effect="WRITE")})

    async def scenario() -> None:
        await runtime.register_mcp_server(config)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review("server/probe", HostContext("reviewer", "host", "tenant"),
                                    None, pin)
        monkeypatch.setenv("DG_JOURNAL_FAIL_AT", failure_point)
        monkeypatch.setenv("DG_JOURNAL_FAIL_KIND", "FULL")
        if failure_point == "dispatch:before-commit":
            with pytest.raises(_native.JournalUnavailableError) as error:
                await runtime.invoke("server/probe", {}, HostContext("alice", "agent", "tenant"))
            assert error.value.code == "JOURNAL_UNAVAILABLE"
            assert calls == [0]
        else:
            result = await runtime.invoke("server/probe", {}, HostContext("alice", "agent", "tenant"))
            assert result.state == "UNKNOWN_AFTER_DISPATCH" and result.unknown
            assert calls == [1]

    asyncio.run(scenario())
