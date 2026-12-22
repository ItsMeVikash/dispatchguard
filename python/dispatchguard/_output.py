"""Bounded strict JSON normalization of callable results."""

from __future__ import annotations

import json
from typing import Any


class _TooLarge(Exception):
    pass


def normalize(value: Any, max_bytes: int) -> tuple[Any | None, str | None]:
    """Return a JSON value or a redacted withholding reason."""
    try:
        encoder = json.JSONEncoder(ensure_ascii=False, allow_nan=False, separators=(",", ":"))
        size = 0
        chunks: list[str] = []
        for chunk in encoder.iterencode(value):
            size += len(chunk.encode("utf-8"))
            if size > max_bytes:
                raise _TooLarge
            chunks.append(chunk)
        return json.loads("".join(chunks)), None
    except _TooLarge:
        return None, "OUTPUT_TOO_LARGE"
    except (TypeError, ValueError, OverflowError, RecursionError):
        return None, "OUTPUT_NOT_JSON"
