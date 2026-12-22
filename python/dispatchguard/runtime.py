"""Trusted host registration and async callable invocation."""

from __future__ import annotations

import asyncio
import inspect
import json
import time
from collections.abc import Callable, Mapping
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict, dataclass, field
from datetime import UTC, datetime
from pathlib import Path
from typing import Any, cast

from . import _native
from ._output import normalize
from ._scheduling import Admission, BoundedPreflight, wait_future
from .adapters.callable import call
from .contract import DEFAULT_SCOPE_IDENTIFIER, ContractHashes, ToolContract


@dataclass(frozen=True)
class HostContext:
    principal_id: str
    agent_id: str
    tenant_id: str
    metadata: Mapping[str, Any] = field(default_factory=dict)
    deadline: datetime | None = None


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
    output_withheld: bool = False
    withheld_reason: str | None = None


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
        output_withheld=native.output_withheld,
        withheld_reason=native.withheld_reason,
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
                 allowed_resolvers: set[str], approval_ttl_secs: int = 300, *,
                 default_timeout_ms: int = 30_000, global_active_limit: int = 16,
                 per_tool_active_limit: int = 4, waiting_limit: int = 32,
                 preflight_workers: int = 4, preflight_waiting: int = 16,
                 default_output_bytes: int = 262_144) -> None:
        try:
            asyncio.get_running_loop()
        except RuntimeError:
            pass
        else:
            raise RuntimeError("use await Runtime.open(...) inside an event loop")
        if not 1 <= default_timeout_ms <= 3_600_000 or not 1 <= default_output_bytes <= 16_777_216:
            raise _invalid_contract()
        try:
            self._admission = Admission(global_active_limit, per_tool_active_limit, waiting_limit)
            self._preflight = BoundedPreflight(preflight_workers, preflight_waiting)
        except ValueError:
            raise _invalid_contract() from None
        self._target_workers = ThreadPoolExecutor(max_workers=global_active_limit,
                                                   thread_name_prefix="dispatchguard-callable")
        self._output_workers = ThreadPoolExecutor(max_workers=global_active_limit,
                                                   thread_name_prefix="dispatchguard-output")
        self._default_timeout_ms = default_timeout_ms
        self._default_output_bytes = default_output_bytes
        self._native = _native.NativeRuntime(
            str(journal_path), key_id, str(key_path), sorted(allowed_resolvers),
            approval_ttl_secs, global_active_limit, per_tool_active_limit,
        )
        self._tools: dict[str, _Registered] = {}
        self._pending_tools: dict[str, str] = {}

    @classmethod
    async def open(cls, journal_path: Path, key_id: str, key_path: Path,
                   allowed_resolvers: set[str], approval_ttl_secs: int = 300, **limits: int) -> Runtime:
        return await asyncio.to_thread(cls, journal_path, key_id, key_path,
                                       allowed_resolvers, approval_ttl_secs, **limits)

    def register(self, contract: ToolContract, target: Callable[..., Any], *,
                 allowed_principals: set[str],
                 scope_key: Callable[[dict[str, Any]], str] | None = None,
                 policy: Callable[[HostContext, ToolContract, dict[str, Any],
                                   Mapping[str, Any]], str] | None = None,
                 policy_version: str | None = None,
                 allowed_approvers: Mapping[str, set[str]] | None = None,
                 policy_timeout_ms: int = 250,
                 policy_workers: int = 4) -> ContractHashes:
        if not isinstance(contract, ToolContract) or not callable(target) or inspect.isasyncgenfunction(target) or inspect.isasyncgenfunction(type(target).__call__):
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

    async def _finish(self, permit: Any, state: str, withheld_reason: str | None = None) -> Any:
        completion = asyncio.create_task(asyncio.to_thread(
            self._native.finalize, permit, state, withheld_reason
        ))
        while True:
            try:
                return await asyncio.shield(completion)
            except asyncio.CancelledError:
                if completion.done():
                    return completion.result()

    def _deadline(self, context: HostContext, contract_ms: int | None,
                  entry: float) -> float:
        duration = self._default_timeout_ms / 1000
        if contract_ms is not None:
            duration = min(duration, contract_ms / 1000)
        if context.deadline is not None:
            if not isinstance(context.deadline, datetime) or context.deadline.tzinfo is None or context.deadline.utcoffset() is None:
                raise _invalid()
            duration = min(duration, (context.deadline.astimezone(UTC) - datetime.now(UTC)).total_seconds())
        return entry + max(0.0, duration)

    def _remaining(self, deadline: float) -> float:
        return max(0.0, deadline - time.monotonic())

    async def _stop(self, tool_id: str, context: HostContext, reason: str,
                    preflight: Any | None = None) -> InvocationResult:
        if preflight is None:
            stopping = asyncio.create_task(asyncio.to_thread(self._native.stop_early, tool_id,
                context.principal_id, context.agent_id, context.tenant_id, reason))
        else:
            stopping = asyncio.create_task(asyncio.to_thread(self._native.stop_preflight, preflight, reason))
        native = await self._settle(stopping)
        return _result(native, None)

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

    async def _settle(self, task: asyncio.Task[Any]) -> Any:
        while True:
            try:
                return await asyncio.shield(task)
            except asyncio.CancelledError:
                if task.done():
                    return task.result()

    async def _execute(self, permit: Any, registered: _Registered,
                       arguments: dict[str, Any]) -> tuple[str, Any | None]:
        loop = asyncio.get_running_loop()
        worker = loop.run_in_executor(self._target_workers, call, permit, registered.target, arguments)
        while True:
            try:
                state, value = await asyncio.shield(worker)
                break
            except asyncio.CancelledError:
                if worker.done():
                    state, value = worker.result()
                    break
        if state != "SUCCEEDED":
            return state, None
        if inspect.isgenerator(value) or inspect.isasyncgen(value):
            return "UNKNOWN_AFTER_DISPATCH", None
        if inspect.isawaitable(value):
            try:
                value = await value
            except asyncio.CancelledError:
                return "UNKNOWN_AFTER_DISPATCH", None
            except Exception:  # noqa: BLE001 - target failure evidence
                return "FAILED_REPORTED", None
            except BaseException:  # noqa: BLE001 - no definitive result
                return "UNKNOWN_AFTER_DISPATCH", None
            if inspect.isgenerator(value) or inspect.isasyncgen(value):
                return "UNKNOWN_AFTER_DISPATCH", None
        return "SUCCEEDED", value

    async def _run(self, tool_id: str, arguments: dict[str, Any], context: HostContext,
                   invocation_id: str | None = None, token: str | None = None) -> InvocationResult:
        entry = time.monotonic()
        if not isinstance(arguments, dict):
            raise _invalid()
        deadline = self._deadline(context, None, entry)
        if self._remaining(deadline) == 0:
            return await self._stop(tool_id, context, "DEADLINE_EXCEEDED")

        def encode_input() -> tuple[bytes, bytes]:
            return (json.dumps(arguments, allow_nan=False,
                               separators=(",", ":")).encode("utf-8"),
                    self._metadata_bytes(context))

        encoding = self._preflight.submit(encode_input)
        if encoding is None:
            return await self._stop(tool_id, context, "OVERLOADED")
        try:
            encoded, metadata = await wait_future(encoding, self._remaining(deadline))
        except (TypeError, ValueError, OverflowError):
            native = await asyncio.to_thread(self._native.reject_invalid, tool_id,
                context.principal_id, context.agent_id, context.tenant_id)
            return _result(native, None)
        except TimeoutError:
            return await self._stop(tool_id, context, "DEADLINE_EXCEEDED")
        except asyncio.CancelledError:
            return await self._stop(tool_id, context, "CANCELLED_PRE_DISPATCH")
        contract_ms: int | None = None
        output_bytes = self._default_output_bytes
        if tool_id in self._tools:
            try:
                contract_ms, contract_output = await asyncio.to_thread(self._native.contract_limits, tool_id)
            except asyncio.CancelledError:
                return await self._stop(tool_id, context, "CANCELLED_PRE_DISPATCH")
            if contract_output is not None:
                output_bytes = min(output_bytes, contract_output)
        deadline = min(deadline, self._deadline(context, contract_ms, entry))
        if self._remaining(deadline) == 0:
            return await self._stop(tool_id, context, "DEADLINE_EXCEEDED")
        registered = self._tools.get(tool_id)

        def preflight_job() -> tuple[Any, str]:
            if invocation_id is None:
                validation = self._native.validate_tool(tool_id, encoded,
                    context.principal_id, context.agent_id, context.tenant_id)
                if validation is not None:
                    return validation, ""
            if registered is None:
                if invocation_id is None:
                    raise RuntimeError("native and Python tool registries differ")
                decision = self._native.preflight_resume(invocation_id, token or "", encoded, "",
                    context.principal_id, context.agent_id, context.tenant_id, metadata)
                return decision, ""
            scope = self._scope(registered, json.loads(encoded), context)
            if invocation_id is None:
                decision = self._native.preflight(tool_id, encoded, scope,
                    context.principal_id, context.agent_id, context.tenant_id, metadata)
            else:
                decision = self._native.preflight_resume(invocation_id, token or "", encoded, scope,
                    context.principal_id, context.agent_id, context.tenant_id, metadata)
            return decision, scope

        submission = self._preflight.submit(preflight_job)
        if submission is None:
            return await self._stop(tool_id, context, "OVERLOADED")
        try:
            decision, scope = await wait_future(submission, self._remaining(deadline))
        except TimeoutError:
            return await self._stop(tool_id, context, "DEADLINE_EXCEEDED")
        except asyncio.CancelledError:
            return await self._stop(tool_id, context, "CANCELLED_PRE_DISPATCH")
        if isinstance(decision, _native.NativeResult):
            result = _result(decision, None)
            if result.approval_request is not None:
                self._pending_tools[result.invocation_id] = result.approval_request.tool_id
            return result
        preflight = decision
        ticket = self._admission.request(tool_id)
        if ticket is None:
            return await self._stop(tool_id, context, "OVERLOADED", preflight)
        try:
            await wait_future(ticket, self._remaining(deadline))
        except (TimeoutError, asyncio.CancelledError) as error:
            self._admission.cancel(ticket)
            if ticket.done() and not ticket.cancelled():
                self._admission.release(tool_id)
            stop_reason = "DEADLINE_EXCEEDED" if isinstance(error, TimeoutError) else "CANCELLED_PRE_DISPATCH"
            return await self._stop(tool_id, context, stop_reason, preflight)

        release_later = False
        try:
            admission_task = asyncio.create_task(asyncio.to_thread(self._native.admit, preflight))
            try:
                lease = await asyncio.wait_for(asyncio.shield(admission_task), self._remaining(deadline))
            except (TimeoutError, asyncio.CancelledError) as error:
                await self._settle(admission_task)
                stop_reason = "DEADLINE_EXCEEDED" if isinstance(error, TimeoutError) else "CANCELLED_PRE_DISPATCH"
                return await self._stop(tool_id, context, stop_reason, preflight)
            if lease is None:
                return await self._stop(tool_id, context, "OVERLOADED", preflight)
            final = asyncio.create_task(asyncio.to_thread(self._native.finish_preflight,
                preflight, lease, encoded, scope, context.principal_id, context.agent_id,
                context.tenant_id, int(self._remaining(deadline) * 1000), metadata, token))
            interrupted: str | None = None
            try:
                decision = await asyncio.wait_for(asyncio.shield(final), self._remaining(deadline))
            except TimeoutError:
                interrupted = "UNKNOWN_AFTER_DISPATCH"
                decision = await self._settle(final)
            except asyncio.CancelledError:
                interrupted = "CANCELLED_AFTER_DISPATCH"
                decision = await self._settle(final)
            if isinstance(decision, _native.NativeResult):
                result = _result(decision, None)
                if result.approval_request is not None:
                    self._pending_tools[result.invocation_id] = result.approval_request.tool_id
                return result
            permit = decision
            consumption = asyncio.create_task(asyncio.to_thread(self._native.consume, permit))
            try:
                await asyncio.wait_for(asyncio.shield(consumption), self._remaining(deadline))
            except TimeoutError:
                interrupted = "UNKNOWN_AFTER_DISPATCH"
                await self._settle(consumption)
            except asyncio.CancelledError:
                interrupted = "CANCELLED_AFTER_DISPATCH"
                await self._settle(consumption)
            if interrupted is not None or self._remaining(deadline) == 0:
                native = await self._finish(permit, interrupted or "UNKNOWN_AFTER_DISPATCH")
                return _result(native, None)
            operation = asyncio.create_task(self._execute(permit, cast(_Registered, registered), json.loads(encoded)))
            try:
                state, value = await asyncio.wait_for(asyncio.shield(operation), self._remaining(deadline))
            except (TimeoutError, asyncio.CancelledError) as error:
                release_later = True
                operation.add_done_callback(lambda _finished: self._admission.release(tool_id))
                native = await self._finish(permit, "UNKNOWN_AFTER_DISPATCH" if isinstance(error, asyncio.TimeoutError) else "CANCELLED_AFTER_DISPATCH")
                return _result(native, None)
            if state != "SUCCEEDED":
                native = await self._finish(permit, state)
                return _result(native, None)
            loop = asyncio.get_running_loop()
            output_future = loop.run_in_executor(self._output_workers, normalize, value, output_bytes)
            reason: str | None
            try:
                normalized, reason = await asyncio.wait_for(asyncio.shield(output_future), self._remaining(deadline))
            except (TimeoutError, asyncio.CancelledError):
                normalized, reason = None, "OUTPUT_NORMALIZATION_TIMEOUT"
            native = await self._finish(permit, "SUCCEEDED", reason)
            return _result(native, normalized)
        finally:
            if not release_later:
                self._admission.release(tool_id)

    async def invoke(self, tool_id: str, arguments: dict[str, Any],
                     context: HostContext) -> InvocationResult:
        return await self._run(tool_id, arguments, context)

    async def issue_approval(self, invocation_id: str, approver: HostContext) -> str:
        return await asyncio.to_thread(self._native.issue_approval, invocation_id,
                                       approver.principal_id, approver.tenant_id)

    async def resume(self, invocation_id: str, token: str,
                     arguments: dict[str, Any], context: HostContext) -> InvocationResult:
        tool_id = self._pending_tools.get(invocation_id)
        result = await self._run(tool_id or "", arguments, context, invocation_id, token)
        if result.state != "REJECTED_INVALID" and result.reason_code != "INVALID_APPROVAL":
            self._pending_tools.pop(invocation_id, None)
        return result

    async def resolve(self, record_id: int, outcome: str,
                      actor: HostContext) -> None:
        await asyncio.to_thread(self._native.resolve, record_id, outcome,
                                actor.principal_id, actor.agent_id, actor.tenant_id)
