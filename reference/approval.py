"""Independent test-only approval token reference for ADR-0012."""

from __future__ import annotations

import base64
import hashlib
import hmac
import json
from typing import Any

from reference.canonical import canonicalize_strict_json

TOKEN_DOMAIN = b"dispatchguard:approval-token:v1\x00"
TOKEN_KEY_DOMAIN = b"dispatchguard:approval-token-key:v1"
ARGUMENT_KEY_DOMAIN = b"dispatchguard:approval-arguments-key:v1"


def _jcs(value: Any) -> bytes:
    return canonicalize_strict_json(
        json.dumps(value, ensure_ascii=False, allow_nan=False,
                   separators=(",", ":")).encode("utf-8")
    )


def _derived(root: bytes, domain: bytes) -> bytes:
    return hmac.digest(root, domain, hashlib.sha256)


def arguments_hash(root: bytes, arguments: Any) -> str:
    """Hash validated arguments; test vectors supply already validated values."""
    return hmac.digest(_derived(root, ARGUMENT_KEY_DOMAIN),
                       _jcs(arguments), hashlib.sha256).hex()


def token(root: bytes, claims: dict[str, Any]) -> str:
    payload = _jcs(claims)
    tag = hmac.digest(_derived(root, TOKEN_KEY_DOMAIN),
                      TOKEN_DOMAIN + payload, hashlib.sha256)
    def encode(value: bytes) -> str:
        return base64.urlsafe_b64encode(value).rstrip(b"=").decode("ascii")
    return f"DGAP1.{encode(payload)}.{encode(tag)}"
