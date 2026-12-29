"""Feature-gated native panic containment inside a guarded framework call."""

from __future__ import annotations

import asyncio
import json
from pathlib import Path
from typing import Any

import pytest

pytest.importorskip("pydantic_ai")

from dispatchguard import HostContext, Runtime, ToolContract, _native
from dispatchguard.integrations.pydantic_ai import GuardedAgent
from pydantic_ai.messages import ModelResponse, ToolCallPart
from pydantic_ai.models.function import FunctionModel


@pytest.mark.parametrize("after_dispatch", [False, True])
def test_native_panic_under_guarded_run_is_typed_and_fail_closed(
    tmp_path: Path, after_dispatch: bool
) -> None:
    if not hasattr(_native.NativeRuntime, "inject_panic_before"):
        pytest.skip("requires the fault-injection binding feature")

    class PanickingRuntime(Runtime):
        async def invoke(
            self, tool_id: str, arguments: dict[str, Any], context: HostContext
        ) -> Any:
            if not after_dispatch:
                self._native.inject_panic_before()
            encoded = json.dumps(arguments, separators=(",", ":")).encode()
            permit = self._native.begin(
                tool_id, encoded, "scope", context.principal_id,
                context.agent_id, context.tenant_id,
            )
            self._native.inject_panic_after(permit)
            raise AssertionError("injected panic returned")

    async def scenario() -> None:
        key = tmp_path / "key"
        key.write_bytes(b"K" * 32)
        key.chmod(0o600)
        runtime = await PanickingRuntime.open(
            tmp_path / "journal.sqlite", "key-1", key, set()
        )
        calls = 0

        def target(amount: int) -> int:
            nonlocal calls
            calls += 1
            return amount

        contract = ToolContract(
            id="charge", name="Charge", source_type="PYTHON_CALLABLE",
            source_id="charge", contract_version="1", owner="tests",
            input_schema=True, effect="WRITE",
        )
        runtime.register(contract, target, allowed_principals={"alice"})

        async def model(messages: Any, info: Any) -> ModelResponse:
            return ModelResponse(parts=[ToolCallPart(tool_name="Charge", args={"amount": 1})])

        guarded = await GuardedAgent.create(
            runtime, ["charge"], lambda: HostContext("alice", "agent", "tenant"),
            FunctionModel(model),
        )
        expected = _native.UnknownOutcomeError if after_dispatch else _native.PanicContainedError
        with pytest.raises(expected) as error:
            await guarded.run("go")
        assert calls == 0
        assert error.value.code == (
            "UNKNOWN_AFTER_DISPATCH" if after_dispatch else "PANIC_CONTAINED"
        )
        if after_dispatch:
            assert error.value.unknown and error.value.do_not_retry
            recovered = _native.NativeRuntime(
                str(tmp_path / "journal.sqlite"), "key-1", str(key), []
            )
            recovered.register(json.dumps({
                "id": "charge", "name": "Charge", "source_type": "PYTHON_CALLABLE",
                "source_id": "charge", "contract_version": "1", "owner": "tests",
                "input_schema": True, "effect": "WRITE",
            }).encode(), ["alice"])
            with pytest.raises(_native.DispatchDeniedError):
                recovered.begin(
                    "charge", b'{"amount":2}', "scope", "alice", "agent", "tenant"
                )

    asyncio.run(scenario())
