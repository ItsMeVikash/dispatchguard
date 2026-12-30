"""Public MCP registration and permit path use native contracts and review pins."""

from __future__ import annotations

import asyncio
import json
import sqlite3
from contextlib import asynccontextmanager
from pathlib import Path
from types import SimpleNamespace
from typing import Any

import httpx2
import pytest
from dispatchguard import HostContext, Idempotency, Runtime, _native
from dispatchguard.context import McpServerConfig, McpToolPolicy


class _Tool:
    name = "probe"

    def model_dump(self, **_kwargs: Any) -> dict[str, Any]:
        return {"name": "probe", "inputSchema": {"type": "object"}}


class _Client:
    protocol_version = "2026-07-28"

    @property
    def session(self) -> _Client:
        return self

    async def list_tools(self, **_kwargs: Any) -> Any:
        return SimpleNamespace(tools=[_Tool()])

    async def call_tool(self, _name: str, _arguments: dict[str, Any], **_kwargs: Any) -> Any:
        return SimpleNamespace(result_type="complete", is_error=False,
                               model_dump=lambda **_options: {"content": [{"type": "text", "text": "ok"}]})


def test_public_mcp_path_requires_review_and_returns_result(tmp_path: Path, monkeypatch: Any) -> None:
    from dispatchguard.adapters import mcp

    @asynccontextmanager
    async def fake_client(*_args: Any, **_kwargs: Any) -> Any:
        guard = SimpleNamespace(blocked_reason=None, permit_armed=False,
                                delivery_header=None, tool_request_seen=False)
        yield _Client(), guard

    monkeypatch.setattr(mcp, "sdk_client", fake_client)
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"},
                      default_output_bytes=32)
    config = McpServerConfig("server", "tenant", "https://server.example/mcp", "target-v1",
                             frozenset({"alice"}), frozenset({"reviewer"}), dict)

    async def scenario() -> None:
        assert await runtime.register_mcp_server(config) == ("server/probe",)
        principal = HostContext("alice", "agent", "tenant")
        denied = await runtime.invoke("server/probe", {}, principal)
        assert denied.state == "DENIED"
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review("server/probe", HostContext("reviewer", "host", "tenant"),
                                    None, pin)
        success = await runtime.invoke("server/probe", {}, principal)
        assert success.state == "SUCCEEDED"
        assert success.value is None and success.output_withheld
        assert success.withheld_reason == "OUTPUT_TOO_LARGE"
        rows = await runtime.audit_health()
        assert rows.capacity_bytes > 0

    asyncio.run(scenario())


def test_mcp_refresh_obeys_invocation_deadline(tmp_path: Path, monkeypatch: Any) -> None:
    from dispatchguard.adapters import mcp

    @asynccontextmanager
    async def fake_client(*_args: Any, **_kwargs: Any) -> Any:
        yield _Client(), SimpleNamespace(blocked_reason=None)

    monkeypatch.setattr(mcp, "sdk_client", fake_client)
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"},
                      default_timeout_ms=100)
    config = McpServerConfig("server", "tenant", "https://server.example/mcp", "target-v1",
                             frozenset({"alice"}), frozenset({"reviewer"}), dict)

    async def scenario() -> None:
        await runtime.register_mcp_server(config)
        server = runtime._mcp_servers["server"]
        server.cached_until = 0
        started = asyncio.Event()

        async def slow_refresh(*_args: Any, **_kwargs: Any) -> tuple[str, ...]:
            started.set()
            await asyncio.Event().wait()
            return ()

        monkeypatch.setattr(runtime, "_refresh_mcp_server", slow_refresh)
        result = await runtime.invoke("server/probe", {},
                                      HostContext("alice", "agent", "tenant"))
        assert started.is_set()
        assert result.state == "FAILED_PRE_DISPATCH"
        assert result.reason_code == "DEADLINE_EXCEEDED"
        assert not result.unknown

    asyncio.run(scenario())


def test_mcp_discovery_rejects_duplicate_tool_names(tmp_path: Path, monkeypatch: Any) -> None:
    from dispatchguard.adapters import mcp

    class DuplicateClient(_Client):
        async def list_tools(self, **_kwargs: Any) -> Any:
            return SimpleNamespace(tools=[_Tool(), _Tool()])

    @asynccontextmanager
    async def fake_client(*_args: Any, **_kwargs: Any) -> Any:
        yield DuplicateClient(), SimpleNamespace(blocked_reason=None)

    monkeypatch.setattr(mcp, "sdk_client", fake_client)
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"})
    config = McpServerConfig("server", "tenant", "https://server.example/mcp", "target-v1",
                             frozenset({"alice"}), frozenset({"reviewer"}), dict)

    async def scenario() -> None:
        with pytest.raises(_native.InvalidContractError):
            await runtime.register_mcp_server(config)
        assert runtime.observed_mcp_pin("server/probe") is None

    asyncio.run(scenario())


def test_official_sdk_call_reaches_wire_only_after_journal(tmp_path: Path, monkeypatch: Any) -> None:
    from dispatchguard.adapters import mcp

    seen: list[str] = []
    db = tmp_path / "journal.sqlite"

    async def handler(request: Any) -> Any:
        payload = json.loads(request.content)
        method: str = payload["method"]
        seen.append(method)
        if method == "server/discover":
            result = {"resultType": "complete", "supportedVersions": ["2026-07-28"],
                      "capabilities": {"tools": {}}, "ttlMs": 0, "cacheScope": "private"}
        elif method == "tools/list":
            result = {"resultType": "complete", "tools": [
                {"name": "probe", "inputSchema": {"type": "object"}},
            ], "ttlMs": 0, "cacheScope": "private"}
        elif method == "tools/call":
            with sqlite3.connect(db) as connection:
                assert connection.execute("SELECT COUNT(*) FROM invocations WHERE state='DISPATCHING'").fetchone()[0] == 1
            result = {"resultType": "complete", "content": [{"type": "text", "text": "ok"}],
                      "structuredContent": {"answer": 1}, "isError": False}
        else:
            raise AssertionError(method)
        return httpx2.Response(200, json={"jsonrpc": "2.0", "id": payload["id"], "result": result})

    original = mcp.sdk_client

    @asynccontextmanager
    async def client_with_mock(*args: Any, **kwargs: Any) -> Any:
        async with original(*args, **kwargs, inner=httpx2.MockTransport(handler)) as session:
            yield session

    monkeypatch.setattr(mcp, "sdk_client", client_with_mock)
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(db, "key-1", key, {"ops"})
    config = McpServerConfig("server", "tenant", "https://server.example/mcp", "target-v1",
                             frozenset({"alice"}), frozenset({"reviewer"}), dict)

    async def scenario() -> None:
        await runtime.register_mcp_server(config)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review("server/probe", HostContext("reviewer", "host", "tenant"),
                                    None, pin)
        result = await runtime.invoke("server/probe", {}, HostContext("alice", "agent", "tenant"))
        assert result.state == "SUCCEEDED"
        assert result.audit_event["protocol_version"] == "2026-07-28"
        assert result.value["structuredContent"] == {"answer": 1}

    asyncio.run(scenario())
    assert seen.count("tools/call") == 1
    assert seen[0:2] == ["server/discover", "tools/list"]


@pytest.mark.parametrize("provider_enforced,delivery_mode", [
    (False, "HEADER"), (True, "HEADER"), (True, "META"), (True, "ARGUMENT"),
])
def test_provider_enforced_retry_uses_identical_header_key(
    tmp_path: Path, monkeypatch: Any, provider_enforced: bool, delivery_mode: str,
) -> None:
    from dispatchguard.adapters import mcp

    calls: list[str] = []

    async def handler(request: Any) -> Any:
        payload = json.loads(request.content)
        method = payload["method"]
        if method == "server/discover":
            result = {"resultType": "complete", "supportedVersions": ["2026-07-28"],
                      "capabilities": {"tools": {}}, "ttlMs": 0, "cacheScope": "private"}
        elif method == "tools/list":
            properties = ({"delivery_key": {"type": "string"}}
                          if delivery_mode == "ARGUMENT" else {})
            result = {"resultType": "complete", "tools": [
                {"name": "probe", "inputSchema": {"type": "object",
                                                   "properties": properties}},
            ], "ttlMs": 0, "cacheScope": "private"}
        elif method == "tools/call":
            if delivery_mode == "HEADER":
                calls.append(request.headers["Idempotency-Key"])
            elif delivery_mode == "META":
                calls.append(payload["params"]["_meta"]["idem"])
            else:
                calls.append(payload["params"]["arguments"]["delivery_key"])
            if len(calls) == 1:
                return httpx2.Response(502, json={"error": "upstream unavailable"})
            result = {"resultType": "complete", "content": [{"type": "text", "text": "ok"}],
                      "isError": False}
        else:
            raise AssertionError(method)
        return httpx2.Response(200, json={"jsonrpc": "2.0", "id": payload["id"], "result": result})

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
    parameter = {"HEADER": "Idempotency-Key", "META": "idem",
                 "ARGUMENT": "delivery_key"}[delivery_mode]
    config = McpServerConfig("server", "tenant", "https://server.example/mcp", "target-v1",
        frozenset({"alice"}), frozenset({"reviewer"}), dict,
        tool_policies={"probe": McpToolPolicy(effect="WRITE", idempotency=Idempotency(
            mode=delivery_mode, parameter=parameter,
            guarantee="PROVIDER_ENFORCED" if provider_enforced else "NONE",
            window_ms=60_000 if provider_enforced else None))})

    async def scenario() -> None:
        await runtime.register_mcp_server(config)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review("server/probe", HostContext("reviewer", "host", "tenant"),
                                    None, pin)
        result = await runtime.invoke("server/probe", {}, HostContext("alice", "agent", "tenant"))
        if provider_enforced:
            assert result.state == "SUCCEEDED"
            assert not result.unknown
        else:
            assert result.state == "UNKNOWN_AFTER_DISPATCH" and result.unknown

    asyncio.run(scenario())
    if provider_enforced:
        assert len(calls) == 2 and calls[0] == calls[1]
    else:
        assert len(calls) == 1


def test_incomplete_wire_cap_is_unknown_and_guarded(tmp_path: Path, monkeypatch: Any) -> None:
    from dispatchguard.adapters import mcp

    async def handler(request: Any) -> Any:
        payload = json.loads(request.content)
        method = payload["method"]
        if method == "server/discover":
            result = {"resultType": "complete", "supportedVersions": ["2026-07-28"],
                      "capabilities": {"tools": {}}, "ttlMs": 0, "cacheScope": "private"}
        elif method == "tools/list":
            result = {"resultType": "complete", "tools": [
                {"name": "probe", "inputSchema": {"type": "object"}},
            ], "ttlMs": 0, "cacheScope": "private"}
        else:
            result = {"resultType": "complete", "content": [{"type": "text", "text": "x" * 2000}],
                      "isError": False}
            body = json.dumps({"jsonrpc": "2.0", "id": payload["id"], "result": result}).encode()

            class WireStream(httpx2.AsyncByteStream):
                async def __aiter__(self) -> Any:
                    yield body

                async def aclose(self) -> None:
                    pass

            return httpx2.Response(200, headers={"content-type": "application/json"},
                                   stream=WireStream())
        return httpx2.Response(200, json={"jsonrpc": "2.0", "id": payload["id"], "result": result})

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
        wire_response_bytes=128, tool_policies={"probe": McpToolPolicy(effect="WRITE")})

    async def scenario() -> None:
        await runtime.register_mcp_server(config)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review("server/probe", HostContext("reviewer", "host", "tenant"),
                                    None, pin)
        context = HostContext("alice", "agent", "tenant")
        result = await runtime.invoke("server/probe", {}, context)
        assert result.state == "UNKNOWN_AFTER_DISPATCH"
        assert result.unknown and result.output_withheld
        blocked = await runtime.invoke("server/probe", {}, context)
        assert blocked.state == "DENIED"

    asyncio.run(scenario())


def test_definition_refresh_blocks_stale_pin_until_exact_review(tmp_path: Path, monkeypatch: Any) -> None:
    from dispatchguard.adapters import mcp

    description = ["original"]
    calls = [0]

    async def handler(request: Any) -> Any:
        payload = json.loads(request.content)
        method = payload["method"]
        if method == "server/discover":
            result = {"resultType": "complete", "supportedVersions": ["2026-07-28"],
                      "capabilities": {"tools": {}}, "ttlMs": 0, "cacheScope": "private"}
        elif method == "tools/list":
            result = {"resultType": "complete", "tools": [
                {"name": "probe", "description": description[0],
                 "inputSchema": {"type": "object"}},
            ], "ttlMs": 30_000, "cacheScope": "private"}
        elif method == "tools/call":
            calls[0] += 1
            result = {"resultType": "complete", "content": [{"type": "text", "text": "ok"}],
                      "isError": False}
        else:
            raise AssertionError(method)
        return httpx2.Response(200, json={"jsonrpc": "2.0", "id": payload["id"], "result": result})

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
        semantic_drift_policy="REQUIRE_REVIEW",
        tool_policies={"probe": McpToolPolicy(effect="DESTRUCTIVE")})

    async def scenario() -> None:
        await runtime.register_mcp_server(config)
        first_pin = runtime.observed_mcp_pin("server/probe")
        assert first_pin is not None
        reviewer = HostContext("reviewer", "host", "tenant")
        assert await runtime.review("server/probe", reviewer, None, first_pin)
        description[0] = "changed"
        caller = HostContext("alice", "agent", "tenant")
        blocked = await runtime.invoke("server/probe", {}, caller)
        assert blocked.state == "DENIED"
        assert calls == [0]
        diff = await runtime.diff("server/probe", "tenant")
        assert diff is not None and diff.semantic_changed
        assert diff.decision == "REQUIRE_REVIEW"
        assert await runtime.review("server/probe", reviewer, first_pin, diff.observed)
        allowed = await runtime.invoke("server/probe", {}, caller)
        assert allowed.state == "SUCCEEDED" and calls == [1]

    asyncio.run(scenario())


def test_vetted_mcp_header_mirrors_only_approved_path(tmp_path: Path, monkeypatch: Any) -> None:
    from dispatchguard.adapters import mcp

    seen: list[str] = []

    async def handler(request: Any) -> Any:
        payload = json.loads(request.content)
        method = payload["method"]
        if method == "server/discover":
            result = {"resultType": "complete", "supportedVersions": ["2026-07-28"],
                      "capabilities": {"tools": {}}, "ttlMs": 0, "cacheScope": "private"}
        elif method == "tools/list":
            result = {"resultType": "complete", "tools": [{"name": "probe", "inputSchema": {
                "type": "object", "properties": {"region": {
                    "type": "string", "x-mcp-header": "Region",
                }}, "required": ["region"],
            }}], "ttlMs": 0, "cacheScope": "private"}
        elif method == "tools/call":
            seen.append(request.headers["Mcp-Param-Region"])
            result = {"resultType": "complete", "content": [{"type": "text", "text": "ok"}],
                      "isError": False}
        else:
            raise AssertionError(method)
        return httpx2.Response(200, json={"jsonrpc": "2.0", "id": payload["id"], "result": result})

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
        allowed_headers=frozenset({("/region", "Mcp-Param-Region")}))

    async def scenario() -> None:
        await runtime.register_mcp_server(config)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review("server/probe", HostContext("reviewer", "host", "tenant"),
                                    None, pin)
        result = await runtime.invoke("server/probe", {"region": "east"},
                                      HostContext("alice", "agent", "tenant"))
        assert result.state == "SUCCEEDED"

    asyncio.run(scenario())
    assert seen == ["east"]


@pytest.mark.parametrize("response_kind", ["input_required", "is_error"])
def test_input_required_is_reported_without_sdk_followup(
    tmp_path: Path, monkeypatch: Any, response_kind: str,
) -> None:
    from dispatchguard.adapters import mcp

    calls = [0]

    class InputClient(_Client):
        async def call_tool(self, _name: str, _arguments: dict[str, Any], **_kwargs: Any) -> Any:
            calls[0] += 1
            return (SimpleNamespace(result_type="input_required")
                    if response_kind == "input_required" else
                    SimpleNamespace(result_type="complete", is_error=True))

    @asynccontextmanager
    async def fake_client(*_args: Any, **_kwargs: Any) -> Any:
        guard = SimpleNamespace(blocked_reason=None, permit_armed=False,
                                delivery_header=None, tool_request_seen=False)
        yield InputClient(), guard

    monkeypatch.setattr(mcp, "sdk_client", fake_client)
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"})
    config = McpServerConfig("server", "tenant", "https://server.example/mcp", "target-v1",
        frozenset({"alice"}), frozenset({"reviewer"}), dict)

    async def scenario() -> None:
        await runtime.register_mcp_server(config)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review("server/probe", HostContext("reviewer", "host", "tenant"),
                                    None, pin)
        result = await runtime.invoke("server/probe", {}, HostContext("alice", "agent", "tenant"))
        assert result.state == "FAILED_REPORTED"
        assert result.reason_code == ("UNSUPPORTED_INPUT_REQUEST" if response_kind == "input_required"
                                      else "TOOL_REPORTED_ERROR")
        assert result.outcome_certainty == "REPORTED_FAILURE"
        assert result.evidence == result.reason_code
        assert result.error is not None and result.error.category == "RemoteToolError"

    asyncio.run(scenario())
    assert calls == [1]


@pytest.mark.parametrize("allow_legacy", [False, True])
def test_legacy_fallback_is_explicit_and_audited(
    tmp_path: Path, monkeypatch: Any, allow_legacy: bool,
) -> None:
    from dispatchguard.adapters import mcp

    seen: list[str] = []

    async def handler(request: Any) -> Any:
        body = json.loads(request.content)
        method = body["method"]
        seen.append(method)
        if method == "server/discover":
            return httpx2.Response(200, json={"jsonrpc": "2.0", "id": body["id"],
                                               "error": {"code": -32601, "message": "Method not found"}})
        if method == "initialize":
            result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                      "serverInfo": {"name": "legacy", "version": "1"}}
        elif method == "notifications/initialized":
            return httpx2.Response(202)
        elif method == "tools/list":
            result = {"tools": [{"name": "probe", "inputSchema": {"type": "object"}}]}
        elif method == "tools/call":
            result = {"content": [{"type": "text", "text": "ok"}], "isError": False}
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
        frozenset({"alice"}), frozenset({"reviewer"}), dict, allow_legacy=allow_legacy)

    async def scenario() -> None:
        if not allow_legacy:
            with pytest.raises(_native.InvalidContractError):
                await runtime.register_mcp_server(config)
            return
        await runtime.register_mcp_server(config)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review("server/probe", HostContext("reviewer", "host", "tenant"),
                                    None, pin)
        result = await runtime.invoke("server/probe", {}, HostContext("alice", "agent", "tenant"))
        assert result.state == "SUCCEEDED"
        assert result.audit_event["protocol_version"] == "2025-06-18"

    asyncio.run(scenario())
    assert ("tools/call" in seen) == allow_legacy


def test_caller_cancellation_after_mcp_dispatch_preserves_unknown_guard(
    tmp_path: Path, monkeypatch: Any,
) -> None:
    from dispatchguard.adapters import mcp

    entered = asyncio.Event()
    release = asyncio.Event()

    class SlowClient(_Client):
        async def call_tool(self, _name: str, _arguments: dict[str, Any], **_kwargs: Any) -> Any:
            entered.set()
            await release.wait()
            return await super().call_tool(_name, _arguments, **_kwargs)

    @asynccontextmanager
    async def fake_client(*_args: Any, **_kwargs: Any) -> Any:
        guard = SimpleNamespace(blocked_reason=None, permit_armed=False,
                                delivery_header=None, tool_request_seen=False)
        yield SlowClient(), guard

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
        context = HostContext("alice", "agent", "tenant")
        pending = asyncio.create_task(runtime.invoke("server/probe", {}, context))
        await entered.wait()
        pending.cancel()
        result = await pending
        assert result.state == "CANCELLED_AFTER_DISPATCH" and result.unknown
        blocked = await runtime.invoke("server/probe", {}, context)
        assert blocked.state == "DENIED"
        release.set()

    asyncio.run(scenario())


def test_mcp_deadline_after_dispatch_is_unknown(tmp_path: Path, monkeypatch: Any) -> None:
    from dispatchguard.adapters import mcp

    release = asyncio.Event()

    class SlowClient(_Client):
        async def call_tool(self, _name: str, _arguments: dict[str, Any], **_kwargs: Any) -> Any:
            await release.wait()
            return await super().call_tool(_name, _arguments, **_kwargs)

    @asynccontextmanager
    async def fake_client(*_args: Any, **_kwargs: Any) -> Any:
        guard = SimpleNamespace(blocked_reason=None, permit_armed=False,
                                delivery_header=None, tool_request_seen=False)
        yield SlowClient(), guard

    monkeypatch.setattr(mcp, "sdk_client", fake_client)
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"},
                      default_timeout_ms=2_000)
    config = McpServerConfig("server", "tenant", "https://server.example/mcp", "target-v1",
        frozenset({"alice"}), frozenset({"reviewer"}), dict,
        tool_policies={"probe": McpToolPolicy(effect="WRITE")})

    async def scenario() -> None:
        await runtime.register_mcp_server(config)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review("server/probe", HostContext("reviewer", "host", "tenant"),
                                    None, pin)
        result = await runtime.invoke("server/probe", {}, HostContext("alice", "agent", "tenant"))
        assert result.state == "UNKNOWN_AFTER_DISPATCH" and result.unknown
        assert result.reason_code == "DEADLINE_EXCEEDED"
        release.set()

    asyncio.run(scenario())


def test_mcp_approval_blocks_transport_until_bound_resume(tmp_path: Path, monkeypatch: Any) -> None:
    from dispatchguard.adapters import mcp

    calls = [0]

    class CountingClient(_Client):
        async def call_tool(self, _name: str, _arguments: dict[str, Any], **_kwargs: Any) -> Any:
            calls[0] += 1
            return await super().call_tool(_name, _arguments, **_kwargs)

    @asynccontextmanager
    async def fake_client(*_args: Any, **_kwargs: Any) -> Any:
        guard = SimpleNamespace(blocked_reason=None, permit_armed=False,
                                delivery_header=None, tool_request_seen=False)
        yield CountingClient(), guard

    monkeypatch.setattr(mcp, "sdk_client", fake_client)
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"})

    def policy(_host: HostContext, _contract: Any, _arguments: dict[str, Any],
               _metadata: Any) -> str:
        return "REQUIRE_APPROVAL"

    config = McpServerConfig("server", "tenant", "https://server.example/mcp", "target-v1",
        frozenset({"alice"}), frozenset({"reviewer"}), dict,
        policy=policy, policy_version="approval-v1", allowed_approvers=frozenset({"approver"}))

    async def scenario() -> None:
        await runtime.register_mcp_server(config)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review("server/probe", HostContext("reviewer", "host", "tenant"),
                                    None, pin)
        caller = HostContext("alice", "agent", "tenant")
        waiting = await runtime.invoke("server/probe", {}, caller)
        assert waiting.state == "AWAITING_APPROVAL" and calls == [0]
        token = await runtime.issue_approval(waiting.invocation_id,
                                             HostContext("approver", "host", "tenant"))
        completed = await runtime.resume(waiting.invocation_id, token, {}, caller)
        assert completed.state == "SUCCEEDED" and calls == [1]

    asyncio.run(scenario())


def test_invalid_and_policy_denied_mcp_never_enter_transport(tmp_path: Path, monkeypatch: Any) -> None:
    from dispatchguard.adapters import mcp

    calls = [0]

    class RestrictedClient(_Client):
        async def list_tools(self, **_kwargs: Any) -> Any:
            class Tool:
                name = "probe"

                def model_dump(self, **_options: Any) -> dict[str, Any]:
                    return {"name": "probe", "inputSchema": {
                        "type": "object", "properties": {"value": {"type": "integer"}},
                        "required": ["value"], "additionalProperties": False,
                    }}

            return SimpleNamespace(tools=[Tool()])

        async def call_tool(self, _name: str, _arguments: dict[str, Any], **_kwargs: Any) -> Any:
            calls[0] += 1
            return await super().call_tool(_name, _arguments, **_kwargs)

    @asynccontextmanager
    async def fake_client(*_args: Any, **_kwargs: Any) -> Any:
        guard = SimpleNamespace(blocked_reason=None, permit_armed=False,
                                delivery_header=None, tool_request_seen=False)
        yield RestrictedClient(), guard

    monkeypatch.setattr(mcp, "sdk_client", fake_client)
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"})
    config = McpServerConfig("server", "tenant", "https://server.example/mcp", "target-v1",
        frozenset({"alice"}), frozenset({"reviewer"}), dict,
        policy=lambda *_args: "DENY", policy_version="deny-v1")

    async def scenario() -> None:
        await runtime.register_mcp_server(config)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review("server/probe", HostContext("reviewer", "host", "tenant"),
                                    None, pin)
        caller = HostContext("alice", "agent", "tenant")
        invalid = await runtime.invoke("server/probe", {}, caller)
        assert invalid.state == "REJECTED_INVALID"
        denied = await runtime.invoke("server/probe", {"value": 1}, caller)
        assert denied.state == "DENIED"
        assert calls == [0]

    asyncio.run(scenario())


def test_mcp_overload_has_no_second_tool_call(tmp_path: Path, monkeypatch: Any) -> None:
    from dispatchguard.adapters import mcp

    entered = asyncio.Event()
    release = asyncio.Event()
    calls = [0]

    class SlowClient(_Client):
        async def call_tool(self, _name: str, _arguments: dict[str, Any], **_kwargs: Any) -> Any:
            calls[0] += 1
            entered.set()
            await release.wait()
            return await super().call_tool(_name, _arguments, **_kwargs)

    @asynccontextmanager
    async def fake_client(*_args: Any, **_kwargs: Any) -> Any:
        guard = SimpleNamespace(blocked_reason=None, permit_armed=False,
                                delivery_header=None, tool_request_seen=False)
        yield SlowClient(), guard

    monkeypatch.setattr(mcp, "sdk_client", fake_client)
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"},
                      global_active_limit=1, per_tool_active_limit=1, waiting_limit=0)
    config = McpServerConfig("server", "tenant", "https://server.example/mcp", "target-v1",
        frozenset({"alice"}), frozenset({"reviewer"}), dict)

    async def scenario() -> None:
        await runtime.register_mcp_server(config)
        pin = runtime.observed_mcp_pin("server/probe")
        assert pin is not None
        assert await runtime.review("server/probe", HostContext("reviewer", "host", "tenant"),
                                    None, pin)
        caller = HostContext("alice", "agent", "tenant")
        first = asyncio.create_task(runtime.invoke("server/probe", {}, caller))
        await entered.wait()
        overloaded = await runtime.invoke("server/probe", {}, caller)
        assert overloaded.state == "FAILED_PRE_DISPATCH"
        assert overloaded.reason_code == "OVERLOADED" and calls == [1]
        release.set()
        assert (await first).state == "SUCCEEDED"

    asyncio.run(scenario())
