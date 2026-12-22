"""Per-runtime bounded work submission and cross-loop callable admission."""

from __future__ import annotations

import asyncio
import threading
from collections import deque
from collections.abc import Callable
from concurrent.futures import Future, ThreadPoolExecutor
from dataclasses import dataclass
from typing import Any, TypeVar

T = TypeVar("T")


class BoundedPreflight:
    def __init__(self, workers: int, waiting: int) -> None:
        if not 1 <= workers <= 32 or not 0 <= waiting <= 1024:
            raise ValueError("invalid preflight limits")
        self._executor = ThreadPoolExecutor(max_workers=workers, thread_name_prefix="dispatchguard-preflight")
        self._capacity = threading.BoundedSemaphore(workers + waiting)

    def submit(self, function: Callable[..., T], *args: Any) -> Future[T] | None:
        if not self._capacity.acquire(blocking=False):
            return None
        try:
            future: Future[T] = self._executor.submit(function, *args)
        except RuntimeError:
            self._capacity.release()
            raise
        future.add_done_callback(lambda _finished: self._capacity.release())
        return future


@dataclass
class _Entry:
    tool_id: str
    future: Future[bool]


class Admission:
    def __init__(self, global_limit: int, per_tool_limit: int, waiting: int) -> None:
        if not 1 <= global_limit <= 1024 or not 1 <= per_tool_limit <= global_limit or not 0 <= waiting <= 4096:
            raise ValueError("invalid callable admission limits")
        self._global_limit = global_limit
        self._per_tool_limit = per_tool_limit
        self._waiting_limit = waiting
        self._lock = threading.Lock()
        self._active = 0
        self._by_tool: dict[str, int] = {}
        self._waiting: deque[_Entry] = deque()

    def _eligible(self, tool_id: str) -> bool:
        return self._active < self._global_limit and self._by_tool.get(tool_id, 0) < self._per_tool_limit

    def _grant(self, entry: _Entry) -> None:
        self._active += 1
        self._by_tool[entry.tool_id] = self._by_tool.get(entry.tool_id, 0) + 1
        entry.future.set_result(True)

    def request(self, tool_id: str) -> Future[bool] | None:
        entry = _Entry(tool_id, Future())
        with self._lock:
            if not self._waiting and self._eligible(tool_id):
                self._grant(entry)
            elif len(self._waiting) >= self._waiting_limit:
                return None
            else:
                self._waiting.append(entry)
                self._drain()
        return entry.future

    def _drain(self) -> None:
        remaining: deque[_Entry] = deque()
        while self._waiting:
            entry = self._waiting.popleft()
            if entry.future.cancelled():
                continue
            if self._eligible(entry.tool_id):
                self._grant(entry)
            else:
                remaining.append(entry)
        self._waiting = remaining

    def cancel(self, future: Future[bool]) -> None:
        with self._lock:
            if future.cancel():
                self._drain()

    def release(self, tool_id: str) -> None:
        with self._lock:
            count = self._by_tool.get(tool_id, 0)
            if count <= 0:
                raise RuntimeError("callable admission underflow")
            if count == 1:
                del self._by_tool[tool_id]
            else:
                self._by_tool[tool_id] = count - 1
            self._active -= 1
            self._drain()


async def wait_future(future: Future[T], timeout: float) -> T:
    return await asyncio.wait_for(asyncio.shield(asyncio.wrap_future(future)), timeout)
