"""Native journal work is off the asyncio event loop."""

import asyncio
from pathlib import Path
from threading import Event
from typing import Any

from dispatchguard import HostContext, Runtime, ToolContract


def test_event_loop_progresses_while_begin_waits(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    runtime.register(ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
        contract_version="1", owner="tests", input_schema=True,
        effect="READ_ONLY", failure_semantics="ATOMIC",
        scope_key_fn_identifier="scope:v1",
    ), lambda value: value, allowed_principals={"alice"}, scope_key=lambda _: "scope")
    entered = Event()
    release = Event()
    original = runtime._native

    class DelayedNative:
        def __getattr__(self, name: str) -> Any:
            return getattr(original, name)

        def preflight(self, *args: Any) -> Any:
            entered.set()
            assert release.wait(timeout=5)
            return original.preflight(*args)

    runtime._native = DelayedNative()

    async def scenario() -> None:
        task = asyncio.create_task(runtime.invoke("tool", {"value": 1},
                                                  HostContext("alice", "agent", "tenant")))
        await asyncio.to_thread(entered.wait)
        # If begin occupied the event loop, execution could not reach here.
        assert not task.done()
        release.set()
        assert (await task).state == "SUCCEEDED"

    asyncio.run(scenario())


def test_registration_can_run_off_event_loop(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    contract = ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
        contract_version="1", owner="tests", input_schema=True,
    )
    entered = Event()
    release = Event()
    original = runtime._native

    class DelayedNative:
        def __getattr__(self, name: str) -> Any:
            return getattr(original, name)

        def register(self, *args: Any) -> Any:
            entered.set()
            assert release.wait(timeout=5)
            return original.register(*args)

    runtime._native = DelayedNative()

    async def scenario() -> None:
        task = asyncio.create_task(asyncio.to_thread(
            runtime.register, contract, lambda value: value,
            allowed_principals={"alice"},
        ))
        await asyncio.to_thread(entered.wait)
        assert not task.done()
        release.set()
        hashes = await task
        assert len(hashes.local_contract_hash) == 64

    asyncio.run(scenario())
