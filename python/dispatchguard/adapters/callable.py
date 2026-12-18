"""Evidence mapping for a synchronous Python callable."""

from __future__ import annotations

from collections.abc import Callable
from typing import Any

from .. import _native


def call(permit: _native.NativePermit, target: Callable[..., Any],
         arguments: dict[str, Any]) -> tuple[str, Any | None]:
    """Map target evidence after the runtime has consumed this core permit."""
    if not isinstance(permit, _native.NativePermit):
        raise _native.InvalidPermitError("invalid dispatch permit")
    try:
        return "SUCCEEDED", target(**arguments)
    except Exception:  # noqa: BLE001 - target exceptions are reported evidence
        return "FAILED_REPORTED", None
    except BaseException:  # noqa: BLE001 - no definitive result can be reported
        return "UNKNOWN_AFTER_DISPATCH", None
