"""Independent test-only ToolContract fingerprint reference for ADR-0009."""

from __future__ import annotations

import hashlib
import json
from typing import Any

from reference.canonical import canonicalize_strict_json

MAX_SAFE_INTEGER = 9_007_199_254_740_991
REQUIRED = ("id", "name", "source_type", "source_id", "contract_version", "owner")
OPTIONAL = (
    "input_schema", "output_schema", "description", "title", "annotations",
    "structural_extensions", "metadata", "effect", "failure_semantics",
    "idempotency", "retry_policy", "max_execution_time_ms", "max_output_bytes",
    "scope_key_fn_identifier",
)


def _nonempty(value: Any) -> bool:
    return isinstance(value, str) and bool(value.strip())


def _positive_integer(value: Any) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and 0 < value <= MAX_SAFE_INTEGER


def _schema(value: Any) -> bool:
    return isinstance(value, (bool, dict))


def _normalized(source: bytes) -> dict[str, Any]:
    try:
        contract = json.loads(canonicalize_strict_json(source))
        if not isinstance(contract, dict) or any(
            not _nonempty(contract.get(field)) for field in REQUIRED
        ):
            raise ValueError
        if set(contract) - set(REQUIRED) - set(OPTIONAL):
            raise ValueError
        if contract["source_type"] not in ("PYTHON_CALLABLE", "MCP"):
            raise ValueError
        if "input_schema" not in contract or not _schema(contract["input_schema"]):
            raise ValueError
        if contract.get("output_schema") is not None and not _schema(contract["output_schema"]):
            raise ValueError
        if any(contract.get(field) is not None and not isinstance(contract[field], str)
               for field in ("description", "title")):
            raise ValueError
        extensions = contract.get("structural_extensions")
        if extensions is not None and not isinstance(extensions, dict):
            raise ValueError
        for field in ("max_execution_time_ms", "max_output_bytes"):
            if contract.get(field) is not None and not _positive_integer(contract[field]):
                raise ValueError
        for field in ("effect", "failure_semantics"):
            if field not in contract:
                continue
            allowed = ("READ_ONLY", "WRITE", "DESTRUCTIVE", "UNKNOWN") if field == "effect" else ("ATOMIC", "UNKNOWN")
            if contract[field] not in allowed:
                raise ValueError
        scope_id = contract.get("scope_key_fn_identifier")
        if scope_id is not None and not _nonempty(scope_id):
            raise ValueError
        idem = contract.get("idempotency", {"mode": "NONE", "guarantee": "NONE"})
        if not isinstance(idem, dict) or idem.get("mode") not in ("NONE", "HEADER", "META", "ARGUMENT") or idem.get("guarantee") not in ("NONE", "PROVIDER_ENFORCED"):
            raise ValueError
        if set(idem) - {"mode", "parameter", "guarantee", "window_ms"}:
            raise ValueError
        if idem["mode"] == "NONE":
            if idem.get("parameter") is not None:
                raise ValueError
        elif not _nonempty(idem.get("parameter")):
            raise ValueError
        if idem["guarantee"] == "PROVIDER_ENFORCED":
            if idem["mode"] == "NONE" or not _positive_integer(idem.get("window_ms")):
                raise ValueError
        elif idem.get("window_ms") is not None:
            raise ValueError
        retry = contract.get("retry_policy", {})
        keys = (
            "allow_proven_pre_dispatch",
            "allow_atomic_reported_failure",
            "allow_read_only_unknown",
        )
        if not isinstance(retry, dict) or any(
            key not in keys or not isinstance(value, bool) for key, value in retry.items()
        ):
            raise ValueError
        contract["idempotency"] = idem
        contract["retry_policy"] = {key: retry.get(key, False) for key in keys}
        contract["scope_key_fn_identifier"] = scope_id or "DEFAULT_PER_PRINCIPAL"
        contract["structural_extensions"] = extensions or {}
        contract["effect"] = contract.get("effect") or "UNKNOWN"
        contract["failure_semantics"] = contract.get("failure_semantics") or "UNKNOWN"
        return contract
    except (ValueError, TypeError, KeyError, UnicodeError):
        raise ValueError("invalid tool contract") from None


def _hash(kind: str, fields: dict[str, Any]) -> str:
    payload = {"algorithm_version": 1, **fields}
    canonical = canonicalize_strict_json(
        json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    )
    prefix = f"dispatchguard/tool-contract/{kind}".encode("ascii") + b"\x00"
    return hashlib.sha256(prefix + canonical).hexdigest()


def compute_contract_hashes(source: bytes) -> dict[str, str]:
    """Return lowercase hex digests for a strict contract; never use in production."""
    contract = _normalized(source)
    idem = contract["idempotency"]
    idem_fields = {"mode": idem["mode"], "guarantee": idem["guarantee"]}
    if idem["mode"] != "NONE":
        idem_fields["parameter"] = idem["parameter"]
    if idem["guarantee"] == "PROVIDER_ENFORCED":
        idem_fields["window_ms"] = idem["window_ms"]
    return {
        "server_structural_hash": _hash("server-structural", {
            "name": contract["name"],
            "input_schema": contract["input_schema"],
            "output_schema": contract.get("output_schema"),
            "structural_extensions": contract["structural_extensions"],
        }),
        "server_semantic_hash": _hash("server-semantic", {
            "description": contract.get("description"),
            "title": contract.get("title"),
            "annotations": contract.get("annotations"),
        }),
        "local_contract_hash": _hash("local", {
            "id": contract["id"],
            "source_type": contract["source_type"],
            "source_id": contract["source_id"],
            "contract_version": contract["contract_version"],
            "effect": contract["effect"],
            "failure_semantics": contract["failure_semantics"],
            "idempotency": idem_fields,
            "retry_policy": contract["retry_policy"],
            "max_execution_time_ms": contract.get("max_execution_time_ms"),
            "max_output_bytes": contract.get("max_output_bytes"),
            "scope_key_fn_identifier": contract["scope_key_fn_identifier"],
            "owner": contract["owner"],
        }),
    }
