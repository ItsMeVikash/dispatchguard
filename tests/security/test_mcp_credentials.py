"""Credential callbacks are bounded, off-loop, and redacted."""

from __future__ import annotations

import asyncio
from collections.abc import Callable
from concurrent.futures import Future
from pathlib import Path
from threading import Event, get_ident

import pytest
from dispatchguard import Runtime
from dispatchguard._scheduling import BoundedPreflight
from dispatchguard.adapters.mcp import McpTransportError
from dispatchguard.context import McpServerConfig
from dispatchguard.runtime import _McpServer


def test_credential_exception_is_redacted_and_off_loop(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    worker_ids: list[int] = []

    def provider() -> dict[str, str]:
        worker_ids.append(get_ident())
        raise RuntimeError("SECRET_CREDENTIAL_CANARY")

    config = McpServerConfig("server", "tenant", "https://server.example/mcp",
                             "target", frozenset({"alice"}), frozenset({"reviewer"}),
                             provider)
    server = _McpServer(config, BoundedPreflight(1, 1))

    async def scenario() -> None:
        loop_thread = get_ident()
        with pytest.raises(McpTransportError) as error:
            await runtime._mcp_credentials(server)
        assert str(error.value) == "CREDENTIAL_UNAVAILABLE"
        assert worker_ids != [loop_thread]

    asyncio.run(scenario())


def test_credential_saturation_has_finite_workers_and_queue(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    entered = Event()
    release = Event()

    def provider() -> dict[str, str]:
        entered.set()
        release.wait(timeout=10)
        return {}

    config = McpServerConfig("server", "tenant", "https://server.example/mcp",
                             "target", frozenset({"alice"}), frozenset({"reviewer"}),
                             provider, credential_timeout_ms=10_000)
    server = _McpServer(config, BoundedPreflight(1, 1))

    async def scenario() -> None:
        first = asyncio.create_task(runtime._mcp_credentials(server))
        try:
            assert await asyncio.to_thread(entered.wait, 5)
            queued = asyncio.Event()
            submit = server.credentials.submit

            def observe_submit(function: Callable[[], dict[str, str]]) -> Future[dict[str, str]]:
                result = submit(function)
                assert result is not None
                queued.set()
                return result

            server.credentials.submit = observe_submit
            second = asyncio.create_task(runtime._mcp_credentials(server))
            await asyncio.wait_for(queued.wait(), 5)
            server.credentials.submit = submit
            with pytest.raises(McpTransportError, match="CREDENTIAL_OVERLOADED"):
                await runtime._mcp_credentials(server)
        finally:
            release.set()
        await first
        await second

    asyncio.run(scenario())


def test_credential_timeout_fails_closed(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    entered = Event()
    release = Event()

    def provider() -> dict[str, str]:
        entered.set()
        release.wait(timeout=2)
        return {"Authorization": "SECRET_CREDENTIAL_CANARY"}

    config = McpServerConfig("server", "tenant", "https://server.example/mcp",
                             "target", frozenset({"alice"}), frozenset({"reviewer"}),
                             provider, credential_timeout_ms=1)
    server = _McpServer(config, BoundedPreflight(1, 1))

    async def scenario() -> None:
        try:
            with pytest.raises(McpTransportError, match="CREDENTIAL_UNAVAILABLE") as error:
                await runtime._mcp_credentials(server)
            assert "SECRET_CREDENTIAL_CANARY" not in str(error.value)
        finally:
            release.set()

    asyncio.run(scenario())
