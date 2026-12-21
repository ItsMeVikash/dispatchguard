"""Trusted host registration and async callable invocation."""

from __future__ import annotations

import asyncio
import json
from collections.abc import Callable, Mapping
from dataclasses import asdict, dataclass, field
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
    metadata: Mapping[str, Any] = field(default_factory=dict)


@dataclass(frozen=True)
class ApprovalRequest:
    invocation_id: str
    tool_id: str
    principal_id: str
    agent_id: str
    tenant_id: str
    arguments_hash: str
    server_structural_hash: str
    server_semantic_hash: str
    local_contract_hash: str
    policy_version: str
    expires_at: int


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
    approval_request: ApprovalRequest | None


@dataclass(frozen=True)
class _Registered:
    target: Callable[..., Any]
    scope_key: Callable[[dict[str, Any]], str] | None


def _result(native: Any, value: Any | None) -> InvocationResult:
    request = native.approval_request
    return InvocationResult(
        invocation_id=native.invocation_id, state=native.state,
        retry_decision=native.retry_decision, unknown=native.unknown,
        unresolved_record_id=native.unresolved_record_id, value=value,
        audit_event=native.audit_event,
        reason_code=native.reason_code,
        approval_request=ApprovalRequest(**request) if request is not None else None,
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
                 allowed_resolvers: set[str], approval_ttl_secs: int = 300) -> None:
        try:
            asyncio.get_running_loop()
        except RuntimeError:
            pass
        else:
            raise RuntimeError("use await Runtime.open(...) inside an event loop")
        self._native = _native.NativeRuntime(
            str(journal_path), key_id, str(key_path), sorted(allowed_resolvers),
            approval_ttl_secs,
        )
        self._tools: dict[str, _Registered] = {}
        self._pending_tools: dict[str, str] = {}

    @classmethod
    async def open(cls, journal_path: Path, key_id: str, key_path: Path,
                   allowed_resolvers: set[str], approval_ttl_secs: int = 300) -> Runtime:
        return await asyncio.to_thread(cls, journal_path, key_id, key_path,
                                       allowed_resolvers, approval_ttl_secs)

    def register(self, contract: ToolContract, target: Callable[..., Any], *,
                 allowed_principals: set[str],
                 scope_key: Callable[[dict[str, Any]], str] | None = None,
                 policy: Callable[[HostContext, ToolContract, dict[str, Any],
                                   Mapping[str, Any]], str] | None = None,
                 policy_version: str | None = None,
                 allowed_approvers: Mapping[str, set[str]] | None = None,
                 policy_timeout_ms: int = 250,
                 policy_workers: int = 4) -> ContractHashes:
        if not isinstance(contract, ToolContract) or not callable(target):
            raise _invalid_contract()
        if scope_key is not None and not callable(scope_key):
            raise _invalid_contract()
        if (scope_key is None) != (contract.scope_key_fn_identifier == DEFAULT_SCOPE_IDENTIFIER):
            raise _invalid_contract()
        if (policy is None and policy_version is not None) or (
            policy is not None and (not callable(policy) or not policy_version)
        ):
            raise _invalid_contract()
        bridge: Callable[[str, str], str] | None = None
        if policy is not None:
            def bridge(context_json: str, arguments_json: str) -> str:
                data: dict[str, Any] = json.loads(context_json)
                trusted = HostContext(data["principal_id"], data["agent_id"],
                                      data["tenant_id"], data["metadata"])
                validated: dict[str, Any] = json.loads(arguments_json)
                return policy(trusted, contract, validated, trusted.metadata)
        try:
            encoded = json.dumps(asdict(contract), ensure_ascii=False,
                                 allow_nan=False, separators=(",", ":")).encode("utf-8")
        except (TypeError, ValueError, OverflowError):
            raise _invalid_contract() from None
        structural, semantic, local = self._native.register(
            encoded, sorted(allowed_principals), bridge, policy_version,
            sorted((tenant, sorted(ids)) for tenant, ids in
                   (allowed_approvers or {}).items()),
            policy_timeout_ms, policy_workers,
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

    def _metadata_bytes(self, context: HostContext) -> bytes:
        try:
            return json.dumps(context.metadata, allow_nan=False,
                              separators=(",", ":")).encode("utf-8")
        except (TypeError, ValueError, OverflowError):
            raise _invalid() from None

    def _scope(self, registered: _Registered, arguments: dict[str, Any],
               context: HostContext) -> str:
        if registered.scope_key is None:
            return "default-principal\x00" + context.principal_id
        try:
            scope = registered.scope_key(arguments)
        except Exception:  # noqa: BLE001 - trusted callback may include secrets
            raise _invalid() from None
        if not isinstance(scope, str) or not scope:
            raise _invalid()
        return scope

    async def _run_prepared(self, preparation: asyncio.Task[Any],
                            registered: _Registered,
                            encoded: bytes) -> InvocationResult:
        try:
            decision = await asyncio.shield(preparation)
        except asyncio.CancelledError:
            decision = await preparation
            if isinstance(decision, _native.NativeResult):
                return _result(decision, None)
            await asyncio.to_thread(self._native.consume, decision)
            native = await self._finish(decision, "UNKNOWN_AFTER_DISPATCH")
            return _result(native, None)
        if isinstance(decision, _native.NativeResult):
            result = _result(decision, None)
            if result.approval_request is not None:
                self._pending_tools[result.invocation_id] = result.approval_request.tool_id
            return result
        permit = decision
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
        validation = await asyncio.to_thread(self._native.validate_tool, tool_id, encoded,
            context.principal_id, context.agent_id, context.tenant_id)
        if validation is not None:
            return _result(validation, None)
        registered = self._tools.get(tool_id)
        if registered is None:
            raise RuntimeError("native and Python tool registries differ")
        scope_arguments: dict[str, Any] = json.loads(encoded)
        scope = self._scope(registered, scope_arguments, context)
        begin = asyncio.create_task(asyncio.to_thread(
            self._native.prepare, tool_id, encoded, scope,
            context.principal_id, context.agent_id, context.tenant_id,
            self._metadata_bytes(context),
        ))
        return await self._run_prepared(begin, registered, encoded)

    async def issue_approval(self, invocation_id: str, approver: HostContext) -> str:
        return await asyncio.to_thread(self._native.issue_approval, invocation_id,
                                       approver.principal_id, approver.tenant_id)

    async def resume(self, invocation_id: str, token: str,
                     arguments: dict[str, Any], context: HostContext) -> InvocationResult:
        if not isinstance(arguments, dict):
            raise _invalid()
        try:
            encoded = json.dumps(arguments, allow_nan=False,
                                 separators=(",", ":")).encode("utf-8")
        except (TypeError, ValueError, OverflowError):
            raise _invalid() from None
        tool_id = self._pending_tools.get(invocation_id)
        if tool_id is None:
            rejected = await asyncio.to_thread(
                self._native.resume, invocation_id, token, encoded, "",
                context.principal_id, context.agent_id, context.tenant_id,
                self._metadata_bytes(context),
            )
            return _result(rejected, None)
        validation = await asyncio.to_thread(self._native.validate_tool, tool_id, encoded,
            context.principal_id, context.agent_id, context.tenant_id)
        if validation is not None:
            return _result(validation, None)
        registered = self._tools.get(tool_id)
        if registered is None:
            raise _invalid()
        scope = self._scope(registered, json.loads(encoded), context)
        preparation = asyncio.create_task(asyncio.to_thread(
            self._native.resume, invocation_id, token, encoded, scope,
            context.principal_id, context.agent_id, context.tenant_id,
            self._metadata_bytes(context),
        ))
        result = await self._run_prepared(preparation, registered, encoded)
        if result.state != "REJECTED_INVALID" and result.reason_code != "INVALID_APPROVAL":
            self._pending_tools.pop(invocation_id, None)
        return result

    async def resolve(self, record_id: int, outcome: str,
                      actor: HostContext) -> None:
        await asyncio.to_thread(self._native.resolve, record_id, outcome,
                                actor.principal_id, actor.agent_id, actor.tenant_id)
