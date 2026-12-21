"""Trusted host registration and async callable invocation."""

from __future__ import annotations

import asyncio
import json
from collections.abc import Callable, Mapping
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any, cast

from . import _native
from .adapters.callable import call
from .contract import DEFAULT_SCOPE_IDENTIFIER, ContractHashes, ToolContract


@dataclass(frozen=True)
class HostContext:
    principal_id: str
    agent_id: str
    tenant_id: str


@dataclass(frozen=True)
class InvocationResult:
    invocation_id: str
    state: str
    retry_decision: str
    unknown: bool
    unresolved_record_id: int | None
    value: Any | None
    audit_event: Mapping[str, Any]
    reason_code: str | None


@dataclass(frozen=True)
class _Registered:
    target: Callable[..., Any]
    scope_key: Callable[[dict[str, Any]], str] | None


def _result(native: Any, value: Any | None) -> InvocationResult:
    return InvocationResult(
        invocation_id=native.invocation_id, state=native.state,
        retry_decision=native.retry_decision, unknown=native.unknown,
        unresolved_record_id=native.unresolved_record_id, value=value,
        audit_event=native.audit_event,
        reason_code=native.reason_code,
    )


def _invalid() -> Exception:
    error = _native.InvalidInvocationError("invalid invocation")
    error.code = "INVALID_INVOCATION"
    return cast(Exception, error)


def _invalid_contract() -> Exception:
    error = _native.InvalidContractError("invalid tool contract")
    error.code = "INVALID_CONTRACT"
    return cast(Exception, error)


class Runtime:
    """One local journal and trusted callable registry."""

    def __init__(self, journal_path: Path, key_id: str, key_path: Path,
                 allowed_resolvers: set[str]) -> None:
        try:
            asyncio.get_running_loop()
        except RuntimeError:
            pass
        else:
            raise RuntimeError("use await Runtime.open(...) inside an event loop")
        self._native = _native.NativeRuntime(
            str(journal_path), key_id, str(key_path), sorted(allowed_resolvers)
        )
        self._tools: dict[str, _Registered] = {}

    @classmethod
    async def open(cls, journal_path: Path, key_id: str, key_path: Path,
                   allowed_resolvers: set[str]) -> Runtime:
        return await asyncio.to_thread(cls, journal_path, key_id, key_path,
                                       allowed_resolvers)

    def register(self, contract: ToolContract, target: Callable[..., Any], *,
                 allowed_principals: set[str],
                 scope_key: Callable[[dict[str, Any]], str] | None = None) -> ContractHashes:
        if not isinstance(contract, ToolContract) or not callable(target):
            raise _invalid_contract()
        if scope_key is not None and not callable(scope_key):
            raise _invalid_contract()
        if (scope_key is None) != (contract.scope_key_fn_identifier == DEFAULT_SCOPE_IDENTIFIER):
            raise _invalid_contract()
        try:
            encoded = json.dumps(asdict(contract), ensure_ascii=False,
                                 allow_nan=False, separators=(",", ":")).encode("utf-8")
        except (TypeError, ValueError, OverflowError):
            raise _invalid_contract() from None
        structural, semantic, local = self._native.register(
            encoded, sorted(allowed_principals)
        )
        hashes = ContractHashes(structural, semantic, local)
        self._tools[contract.id] = _Registered(target, scope_key)
        return hashes

    async def _finish(self, permit: Any, state: str) -> Any:
        completion = asyncio.create_task(asyncio.to_thread(
            self._native.finalize, permit, state
        ))
        try:
            return await asyncio.shield(completion)
        except asyncio.CancelledError:
            return await completion

    async def invoke(self, tool_id: str, arguments: dict[str, Any],
                     context: HostContext) -> InvocationResult:
        if not isinstance(arguments, dict):
            raise _invalid()
        try:
            encoded = json.dumps(arguments, allow_nan=False, separators=(",", ":")).encode()
        except (TypeError, ValueError, OverflowError):
            native = await asyncio.to_thread(self._native.reject_invalid, tool_id,
                context.principal_id, context.agent_id, context.tenant_id)
            return _result(native, None)
        rejected = await asyncio.to_thread(self._native.validate_tool, tool_id, encoded,
            context.principal_id, context.agent_id, context.tenant_id)
        if rejected is not None:
            return _result(rejected, None)
        registered = self._tools.get(tool_id)
        if registered is None:
            raise RuntimeError("native and Python tool registries differ")
        scope_arguments: dict[str, Any] = json.loads(encoded)
        if registered.scope_key is None:
            scope = "default-principal\x00" + context.principal_id
        else:
            try:
                scope = registered.scope_key(scope_arguments)
            except Exception:  # noqa: BLE001 - scope callback may include secrets
                raise _invalid() from None
        if not isinstance(scope, str) or not scope:
            raise _invalid()
        begin = asyncio.create_task(asyncio.to_thread(
            self._native.begin, tool_id, encoded, scope,
            context.principal_id, context.agent_id, context.tenant_id
        ))
        try:
            permit = await asyncio.shield(begin)
        except asyncio.CancelledError:
            permit = await begin
            await asyncio.to_thread(self._native.consume, permit)
            native = await self._finish(permit, "UNKNOWN_AFTER_DISPATCH")
            return _result(native, None)
        consumption = asyncio.create_task(asyncio.to_thread(self._native.consume, permit))
        try:
            await asyncio.shield(consumption)
        except asyncio.CancelledError:
            await consumption
            native = await self._finish(permit, "UNKNOWN_AFTER_DISPATCH")
            return _result(native, None)
        operation = asyncio.create_task(asyncio.to_thread(
            call, permit, registered.target, json.loads(encoded)
        ))
        try:
            state, value = await asyncio.shield(operation)
        except asyncio.CancelledError:
            native = await self._finish(permit, "UNKNOWN_AFTER_DISPATCH")
            return _result(native, None)
        native = await self._finish(permit, state)
        return _result(native, value)

    async def resolve(self, record_id: int, outcome: str,
                      actor: HostContext) -> None:
        await asyncio.to_thread(self._native.resolve, record_id, outcome,
                                actor.principal_id, actor.agent_id, actor.tenant_id)
