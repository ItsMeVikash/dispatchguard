"""Policy and approval behavior across the public Python and native boundaries."""

import asyncio
import sqlite3
from dataclasses import FrozenInstanceError
from pathlib import Path
from threading import Event

import pytest
from dispatchguard import HostContext, ResultError, Runtime, ToolContract, _native


def runtime_at(tmp_path: Path, ttl: int = 300) -> Runtime:
    key = tmp_path / "key"
    key.write_bytes(b"K" * 32)
    key.chmod(0o600)
    return Runtime(tmp_path / "journal.sqlite", "key-1", key, {"ops"}, ttl)


def contract() -> ToolContract:
    return ToolContract(
        id="tool", name="Tool", source_type="PYTHON_CALLABLE", source_id="tool",
        contract_version="1", owner="tests", input_schema={
            "type": "object", "properties": {"value": {"type": "integer"}},
            "required": ["value"], "additionalProperties": False,
        },
    )


def context(principal: str = "alice", tenant: str = "tenant") -> HostContext:
    return HostContext(principal, "agent", tenant, {"source": "trusted"})


def test_host_intent_and_session_reach_policy_but_model_arguments_do_not(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)
    observed: list[tuple[str | None, str | None, str | None]] = []
    target_calls: list[int] = []

    def policy(host: HostContext, _tool: ToolContract, _args: dict[str, object],
               _metadata: object) -> str:
        observed.append((host.intent_id, host.session_id, host.correlation_id))
        return "ALLOW"

    def target(value: int) -> int:
        target_calls.append(value)
        return value

    runtime.register(contract(), target, allowed_principals={"alice"},
                     policy=policy, policy_version="intent-v1")
    trusted = HostContext("alice", "agent", "tenant", intent_id="intent-7",
                          session_id="session-3", correlation_id="corr-9")
    result = asyncio.run(runtime.invoke("tool", {"value": 7}, trusted))
    assert result.state == "SUCCEEDED"
    assert observed == [("intent-7", "session-3", "corr-9"),
                        ("intent-7", "session-3", "corr-9")]
    assert result.outcome_certainty == "CONFIRMED_SUCCESS"
    assert result.error is None
    assert result.audit_event_id == result.audit_event["event_id"]
    invalid = asyncio.run(runtime.invoke("tool", {"value": 8, "intent_id": "attacker"}, trusted))
    assert invalid.state == "REJECTED_INVALID"
    assert invalid.outcome_certainty == "CONFIRMED_NO_EFFECT"
    assert invalid.error == ResultError("InvalidInput", "INVALID_INVOCATION")
    assert target_calls == [7]


def test_bound_single_use_approval_and_replay(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)
    calls: list[int] = []
    seen: list[str] = []

    def policy(host: HostContext, tool: ToolContract, args: dict[str, object],
               metadata: object) -> str:
        assert host.principal_id == "alice" and tool.id == "tool"
        assert args == {"value": 3} and metadata == {"source": "trusted"}
        seen.append("checked")
        return "REQUIRE_APPROVAL"

    def target(value: int) -> int:
        calls.append(value)
        return value + 1

    runtime.register(contract(), target, allowed_principals={"alice"},
                     policy=policy, policy_version="policy-v1",
                     allowed_approvers={"tenant": {"ops"}})
    pending = asyncio.run(runtime.invoke("tool", {"value": 3}, context()))
    assert pending.state == "AWAITING_APPROVAL"
    assert pending.outcome_certainty is None and pending.error is None
    assert pending.approval_request is not None
    assert pending.approval_request.policy_version == "policy-v1"
    with pytest.raises(FrozenInstanceError):
        pending.approval_request.tool_id = "changed"  # type: ignore[misc]
    assert calls == []
    assert sqlite3.connect(tmp_path / "journal.sqlite").execute(
        "SELECT COUNT(*) FROM invocations").fetchone() == (0,)

    token = asyncio.run(runtime.issue_approval(pending.invocation_id,
                                                context("ops")))
    altered = asyncio.run(runtime.resume(pending.invocation_id, token,
                                         {"value": 4}, context()))
    assert (altered.state, altered.reason_code) == ("DENIED", "INVALID_APPROVAL")
    cross_tenant = asyncio.run(runtime.resume(pending.invocation_id, token,
                                              {"value": 3}, context(tenant="other")))
    assert cross_tenant.state == "DENIED"
    cross_principal = asyncio.run(runtime.resume(
        pending.invocation_id, token, {"value": 3}, context(principal="bob")))
    assert cross_principal.state == "DENIED"
    cross_agent = asyncio.run(runtime.resume(
        pending.invocation_id, token, {"value": 3},
        HostContext("alice", "other-agent", "tenant", {"source": "trusted"})))
    assert cross_agent.state == "DENIED"
    changed_correlation = HostContext("alice", "agent", "tenant", {"source": "trusted"},
                                      correlation_id="changed")
    approved = asyncio.run(runtime.resume(pending.invocation_id, token,
                                          {"value": 3}, changed_correlation))
    assert (approved.state, approved.value, approved.unknown) == ("SUCCEEDED", 4, False)
    replay = asyncio.run(runtime.resume(pending.invocation_id, token,
                                        {"value": 3}, context()))
    assert (replay.state, replay.reason_code) == ("DENIED", "INVALID_APPROVAL")
    assert calls == [3] and len(seen) == 3


def test_policy_denial_and_callback_error_are_redacted(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)
    calls = 0

    def target(value: int) -> int:
        nonlocal calls
        calls += 1
        return value

    def bad_policy(*_: object) -> str:
        raise RuntimeError("policy-secret-canary")

    runtime.register(contract(), target, allowed_principals={"alice"},
                     policy=bad_policy, policy_version="v1")
    denied = asyncio.run(runtime.invoke("tool", {"value": 1}, context()))
    assert (denied.state, denied.reason_code) == ("DENIED", "DENIED")
    assert "policy-secret-canary" not in str(denied.audit_event)
    assert "policy-secret-canary" not in str(denied)
    assert calls == 0
    assert sqlite3.connect(tmp_path / "journal.sqlite").execute(
        "SELECT COUNT(*) FROM invocations").fetchone() == (0,)


def test_policy_timeout_saturation_and_late_completion_fail_closed(
    tmp_path: Path,
) -> None:
    runtime = runtime_at(tmp_path)
    entered = Event()
    release = Event()
    finished = Event()
    calls = 0

    def blocking_policy(*_: object) -> str:
        entered.set()
        assert release.wait(5)
        finished.set()
        return "ALLOW"

    def target(value: int) -> int:
        nonlocal calls
        calls += 1
        return value

    runtime.register(contract(), target, allowed_principals={"alice"},
                     policy=blocking_policy, policy_version="v1",
                     policy_timeout_ms=20, policy_workers=1)
    try:
        first = asyncio.run(runtime.invoke("tool", {"value": 1}, context()))
        assert entered.wait(5)
        second = asyncio.run(runtime.invoke("tool", {"value": 1}, context()))
        assert first.state == second.state == "DENIED"
    finally:
        release.set()
    assert finished.wait(5)
    assert calls == 0


def test_restart_loses_pending_request(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)
    runtime.register(contract(), lambda value: value, allowed_principals={"alice"},
                     policy=lambda *_: "REQUIRE_APPROVAL", policy_version="v1",
                     allowed_approvers={"tenant": {"ops"}})
    pending = asyncio.run(runtime.invoke("tool", {"value": 3}, context()))
    token = asyncio.run(runtime.issue_approval(pending.invocation_id, context("ops")))
    restarted = runtime_at(tmp_path)
    rejected = asyncio.run(restarted.resume(pending.invocation_id, token,
                                            {"value": 3}, context()))
    assert (rejected.state, rejected.reason_code) == ("DENIED", "INVALID_APPROVAL")


def test_concurrent_resume_issues_one_permit(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)
    calls = 0

    def target(value: int) -> int:
        nonlocal calls
        calls += 1
        return value

    runtime.register(contract(), target, allowed_principals={"alice"},
                     policy=lambda *_: "REQUIRE_APPROVAL", policy_version="v1",
                     allowed_approvers={"tenant": {"ops"}})

    async def scenario() -> list[str]:
        pending = await runtime.invoke("tool", {"value": 3}, context())
        token = await runtime.issue_approval(pending.invocation_id, context("ops"))
        first, second = await asyncio.gather(
            runtime.resume(pending.invocation_id, token, {"value": 3}, context()),
            runtime.resume(pending.invocation_id, token, {"value": 3}, context()),
        )
        return [first.state, second.state]

    assert sorted(asyncio.run(scenario())) == ["DENIED", "SUCCEEDED"]
    assert calls == 1


def test_direct_native_begin_cannot_bypass_approval(tmp_path: Path) -> None:
    runtime = runtime_at(tmp_path)
    calls = 0

    def target(value: int) -> int:
        nonlocal calls
        calls += 1
        return value

    runtime.register(contract(), target, allowed_principals={"alice"},
                     policy=lambda *_: "REQUIRE_APPROVAL", policy_version="v1")
    with pytest.raises(_native.DispatchDeniedError):
        runtime._native.begin("tool", b'{"value":1}', "scope",
                              "alice", "agent", "tenant")
    decision = runtime._native.prepare("tool", b'{"value":1}', "scope",
                                       "alice", "agent", "tenant")
    assert isinstance(decision, _native.NativeResult)
    assert decision.state == "AWAITING_APPROVAL"
    assert calls == 0
