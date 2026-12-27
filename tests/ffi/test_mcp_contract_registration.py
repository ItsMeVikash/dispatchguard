"""The MCP-only schema profile is enforced at the native registry boundary."""

import json
from pathlib import Path

import pytest
from dispatchguard import _native


def test_mcp_header_requires_exact_host_allowlist(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = _native.NativeRuntime(str(tmp_path / "journal.sqlite"), "key-1", str(key), [])
    contract = json.dumps({
        "id": "server/tool", "name": "tool", "source_type": "MCP",
        "source_id": "server-target-v1", "contract_version": "1", "owner": "host",
        "input_schema": {"type": "object", "properties": {
            "region": {"type": "string", "x-mcp-header": "Region"},
        }},
        "structural_extensions": {
            "mcp_server_id": "server",
            "routing_headers": [["/region", "Mcp-Param-Region"]],
        },
    }).encode()
    with pytest.raises(_native.InvalidContractError):
        runtime.register_mcp_contract(contract, ["alice"], [])
    with pytest.raises(_native.InvalidContractError):
        runtime.register_mcp_contract(contract, ["alice"],
                                      [("/region", "Mcp-Param-Other")])
    hashes = runtime.register_mcp_contract(
        contract, ["alice"], [("/region", "Mcp-Param-Region")],
    )
    assert len(hashes) == 3 and all(len(value) == 64 for value in hashes)
    with pytest.raises(_native.DuplicateToolError):
        runtime.register_mcp_contract(
            contract, ["alice"], [("/region", "Mcp-Param-Region")],
        )

    runtime.configure_mcp_review("tenant-a", "server/tool", ["reviewer"],
                                 "REJECT", "REQUIRE_REVIEW", False)
    pin = (*hashes, "1")
    runtime.observe_mcp_contract("tenant-a", "server/tool", pin)
    assert runtime.diff_mcp_contract("tenant-a", "server/tool") is None
    with pytest.raises(_native.DispatchDeniedError):
        runtime.review_mcp_contract("tenant-a", "server/tool", "attacker", None, pin)
    assert runtime.review_mcp_contract("tenant-a", "server/tool", "reviewer", None, pin)
    assert runtime.diff_mcp_contract("tenant-a", "server/tool") == (
        False, False, False, False, "EXACT", pin, pin,
    )
    assert not runtime.review_mcp_contract("tenant-a", "server/tool", "reviewer", None, pin)
    assert runtime.drain_audit("tenant-b", 10) == []
    assert runtime.drain_audit("tenant-a", 10)
    permit = runtime.begin("server/tool", b"{}", "scope", "alice", "agent", "tenant-a")
    assert runtime.mcp_delivery_key(permit) is None
    runtime.consume(permit)
    result = runtime.finalize_mcp(permit, "TOOL_ERROR")
    assert (result.state, result.retry_decision, result.reason_code) == (
        "FAILED_REPORTED", "DENY_RETRY", "TOOL_REPORTED_ERROR",
    )
    with pytest.raises(_native.DispatchDeniedError):
        runtime.begin("server/tool", b"{}", "scope", "alice", "agent", "tenant-a")


def test_native_mcp_constructor_and_bound_retry(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = _native.NativeRuntime(str(tmp_path / "journal.sqlite"), "key-1", str(key), [])
    definition = {"name": "tool", "input_schema": True}
    trusted = {
        "server_id": "server", "target_identifier": "target-v1", "owner": "host",
        "contract_version": "1", "effect": "WRITE", "failure_semantics": "UNKNOWN",
        "idempotency": {"mode": "HEADER", "parameter": "Idempotency-Key",
                        "guarantee": "PROVIDER_ENFORCED", "window_ms": 60_000},
        "retry_policy": {"allow_proven_pre_dispatch": False,
                         "allow_atomic_reported_failure": False,
                         "allow_read_only_unknown": False},
        "max_execution_time_ms": None, "max_output_bytes": None,
        "scope_key_fn_identifier": "DEFAULT_PER_PRINCIPAL", "allowed_headers": [],
    }
    encoded = runtime.make_mcp_contract(json.dumps(definition).encode(),
                                        json.dumps(trusted).encode())
    assert json.loads(encoded)["id"] == "server/tool"
    hashes = runtime.register_mcp_contract(encoded, ["alice"], [])
    runtime.configure_mcp_review("tenant", "server/tool", ["reviewer"],
                                 "REJECT", "REQUIRE_REVIEW", False)
    pin = (*hashes, "1")
    runtime.observe_mcp_contract("tenant", "server/tool", pin)
    assert runtime.review_mcp_contract("tenant", "server/tool", "reviewer", None, pin)
    first = runtime.begin("server/tool", b"{}", "scope", "alice", "agent", "tenant")
    provider_key = runtime.mcp_delivery_key(first)
    assert isinstance(provider_key, str) and len(provider_key) == 64
    runtime.consume(first)
    with pytest.raises(_native.InvalidInvocationError):
        runtime.finalize_mcp(first, "SUCCEEDED_FROM_EXCEPTION_TEXT")
    unknown = runtime.finalize_mcp(first, "TRANSPORT_INTERRUPTED")
    assert (unknown.state, unknown.unknown, unknown.retry_decision) == (
        "UNKNOWN_AFTER_DISPATCH", True, "ALLOW_RETRY",
    )
    retry = runtime.authorize_mcp_retry(first, b"{}", "scope", "alice", "agent", "tenant")
    assert runtime.mcp_delivery_key(retry) == provider_key
    runtime.consume(retry)
    success = runtime.finalize_mcp(retry, "TOOL_SUCCESS")
    assert success.state == "SUCCEEDED"
    assert not success.unknown


def test_argument_delivery_parameter_is_removed_from_public_schema(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = _native.NativeRuntime(str(tmp_path / "journal.sqlite"), "key-1", str(key), [])
    definition = {"name": "tool", "input_schema": {
        "type": "object", "properties": {"value": {"type": "string"},
                                          "delivery_key": {"type": "string"}},
        "required": ["value", "delivery_key"], "additionalProperties": False,
    }}
    trusted = {
        "server_id": "server", "target_identifier": "target-v1", "owner": "host",
        "contract_version": "1", "effect": "WRITE", "failure_semantics": "UNKNOWN",
        "idempotency": {"mode": "ARGUMENT", "parameter": "delivery_key",
                        "guarantee": "PROVIDER_ENFORCED", "window_ms": 60_000},
        "retry_policy": {"allow_proven_pre_dispatch": False,
                         "allow_atomic_reported_failure": False,
                         "allow_read_only_unknown": False},
        "max_execution_time_ms": None, "max_output_bytes": None,
        "scope_key_fn_identifier": "DEFAULT_PER_PRINCIPAL", "allowed_headers": [],
    }
    encoded = runtime.make_mcp_contract(json.dumps(definition).encode(),
                                        json.dumps(trusted).encode())
    contract = json.loads(encoded)
    assert "delivery_key" not in contract["input_schema"]["properties"]
    assert contract["input_schema"]["required"] == ["value"]
    assert contract["structural_extensions"]["provider_delivery_schema"] == definition["input_schema"]
