"""Independent test-only RFC 8785 path with DispatchGuard strict input rules."""

import json
import math
from typing import NoReturn

import rfc8785

MAX_SAFE_INTEGER = 9_007_199_254_740_991


def _reject_constant(_value: str) -> NoReturn:
    raise ValueError("invalid JSON input")


def _parse_integer(value: str) -> int:
    number = int(value)
    if abs(number) > MAX_SAFE_INTEGER:
        raise ValueError("invalid JSON input")
    return number


def _parse_float(value: str) -> float:
    number = float(value)
    if not math.isfinite(number) or (
        number.is_integer() and abs(number) > MAX_SAFE_INTEGER
    ):
        raise ValueError("invalid JSON input")
    return number


def _unique_object(pairs: list[tuple[str, object]]) -> dict[str, object]:
    value: dict[str, object] = {}
    for key, item in pairs:
        if key in value:
            raise ValueError("invalid JSON input")
        value[key] = item
    return value


def canonicalize_strict_json(source: bytes) -> bytes:
    """Return JCS bytes or a redacted input error; never use this in production."""
    try:
        value = json.loads(
            source.decode("utf-8"),
            object_pairs_hook=_unique_object,
            parse_int=_parse_integer,
            parse_float=_parse_float,
            parse_constant=_reject_constant,
        )
        return rfc8785.dumps(value)
    except (UnicodeError, ValueError, TypeError, OverflowError, rfc8785.CanonicalizationError):
        raise ValueError("invalid JSON input") from None
