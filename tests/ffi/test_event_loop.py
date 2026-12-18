"""Native journal work is off the asyncio event loop."""

import asyncio
from pathlib import Path
from threading import Event
from typing import Any

from dispatchguard import HostContext, Runtime


def test_event_loop_progresses_while_begin_waits(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, set())
    runtime.register("tool", lambda value: value, effect="READ_ONLY",
                     failure_semantics="ATOMIC", allowed_principals={"alice"},
                     scope_key=lambda _: "scope")
    entered = Event()
    release = Event()
    original = runtime._native

    class DelayedNative:
        def __getattr__(self, name: str) -> Any:
            return getattr(original, name)

        def begin(self, *args: Any) -> Any:
            entered.set()
            assert release.wait(timeout=5)
            return original.begin(*args)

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
