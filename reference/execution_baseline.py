"""Test-only Python callable baseline, not a DispatchGuard runtime fallback.

This intentionally measures only a local call and one lost-response observation.
It has no journal, policy, approval, permit, or durable replay guard.
"""

from __future__ import annotations

from collections.abc import Callable
from dataclasses import dataclass
from typing import Any


@dataclass(frozen=True)
class BaselineObservation:
    status: str
    value: Any | None


def execute_once(target: Callable[..., Any], arguments: dict[str, Any]) -> BaselineObservation:
    try:
        return BaselineObservation("CONFIRMED", target(**arguments))
    except TimeoutError:
        return BaselineObservation("UNKNOWN", None)
    except Exception:  # noqa: BLE001 - test-only observation; raw error is discarded
        return BaselineObservation("REPORTED_FAILURE", None)
