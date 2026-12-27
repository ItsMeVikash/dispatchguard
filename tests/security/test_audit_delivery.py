"""Trusted audit drain is tenant-scoped, repeatable, and redacted."""

import asyncio
import json
from pathlib import Path

from dispatchguard import HostContext, Runtime, ToolContract


def test_audit_drain_ack_and_tenant_isolation(tmp_path: Path) -> None:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    runtime = Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"})
    contract = ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
        contract_version="1", owner="tests", input_schema=True,
    )
    runtime.register(contract, lambda secret: {"secret": secret},
                     allowed_principals={"alice"})
    canary = "SECRET_CANARY_7"
    result = asyncio.run(runtime.invoke("tool", {"secret": canary},
                                        HostContext("alice", "agent", "tenant-a")))
    assert result.state == "SUCCEEDED"
    assert asyncio.run(runtime.drain_audit("tenant-b")) == ()
    events = asyncio.run(runtime.drain_audit("tenant-a"))
    assert events
    assert [event.event_id for event in events] == [
        event.event_id for event in asyncio.run(runtime.drain_audit("tenant-a"))
    ]
    assert all(canary not in json.dumps(event.redacted_event) for event in events)
    health = asyncio.run(runtime.audit_health())
    assert health.pending_events >= len(events)
    restarted = Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"})
    replayed = asyncio.run(restarted.drain_audit("tenant-a"))
    assert [event.event_id for event in replayed] == [event.event_id for event in events]
    assert asyncio.run(restarted.ack_audit("tenant-b", [event.event_id for event in events])) == 0
    assert asyncio.run(restarted.ack_audit("tenant-a", [event.event_id for event in events])) == len(events)
    assert asyncio.run(restarted.drain_audit("tenant-a")) == ()
