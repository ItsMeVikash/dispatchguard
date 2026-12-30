"""Trusted host registration and async callable invocation."""

from __future__ import annotations

import asyncio
import inspect
import json
import secrets
import time
from collections.abc import Callable, Mapping
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict, dataclass, field
from datetime import UTC, datetime
from pathlib import Path
from threading import Lock
from typing import Any, cast

from . import _native
from ._output import normalize
from ._scheduling import Admission, BoundedPreflight, wait_future
from .adapters.callable import call
from .context import (
    AuditDelivery,
    AuditHealth,
    HostContext,
    McpContractPin,
    McpDriftDiff,
    McpServerConfig,
    McpToolPolicy,
)
from .contract import (
    DEFAULT_SCOPE_IDENTIFIER,
    ContractHashes,
    Idempotency,
    RetryPolicy,
    ToolContract,
)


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
class ResultError:
    category: str
    code: str | None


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
    effect_uncertain: bool = False
    do_not_retry: bool = False
    model_message: str | None = None
    outcome_certainty: str | None = None
    evidence: str | None = None
    error: ResultError | None = None
    audit_event_id: str | None = None


@dataclass(frozen=True)
class RegisteredToolDefinition:
    tool_id: str
    name: str
    description: str | None
    input_schema: Any


@dataclass(frozen=True)
class _Registered:
    target: Callable[..., Any]
    scope_key: Callable[[dict[str, Any]], str] | None


@dataclass
class _McpServer:
    config: McpServerConfig
    credentials: BoundedPreflight
    cached_until: float = 0.0
    protocol_version: str | None = None
    discovered_names: frozenset[str] = frozenset()
    tool_headers: dict[str, tuple[tuple[str, str], ...]] | None = None
    tool_definitions: dict[str, bytes] | None = None
    refresh_lock: Lock = field(default_factory=Lock)


def _result(native: Any, value: Any | None) -> InvocationResult:
    request = native.approval_request
    native_error = native.error
    return InvocationResult(
        invocation_id=native.invocation_id, state=native.state,
        retry_decision=native.retry_decision, unknown=native.unknown,
        unresolved_record_id=native.unresolved_record_id, value=value,
        audit_event=native.audit_event,
        reason_code=native.reason_code,
        approval_request=ApprovalRequest(**request) if request is not None else None,
        output_withheld=native.output_withheld,
        withheld_reason=native.withheld_reason,
        effect_uncertain=native.effect_uncertain,
        do_not_retry=native.do_not_retry,
        model_message=native.model_message,
        outcome_certainty=native.outcome_certainty,
        evidence=native.evidence,
        error=ResultError(*native_error) if native_error is not None else None,
        audit_event_id=native.audit_event_id,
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
        self._mcp_servers: dict[str, _McpServer] = {}
        self._mcp_tools: dict[str, _McpServer] = {}
        self._mcp_pins: dict[str, McpContractPin] = {}
        self._pending_tools: dict[str, str] = {}

    @classmethod
    async def open(cls, journal_path: Path, key_id: str, key_path: Path,
                   allowed_resolvers: set[str], approval_ttl_secs: int = 300, **limits: int) -> Runtime:
        return await asyncio.to_thread(cls, journal_path, key_id, key_path,
                                       allowed_resolvers, approval_ttl_secs, **limits)

    async def drain_audit(self, tenant_id: str, limit: int = 100) -> tuple[AuditDelivery, ...]:
        """Read redacted events for a trusted tenant; IDs repeat until acknowledged."""
        rows = await asyncio.to_thread(self._native.drain_audit, tenant_id, limit)
        return tuple(AuditDelivery(event_id, json.loads(payload)) for event_id, payload in rows)

    async def ack_audit(self, tenant_id: str, event_ids: list[str]) -> int:
        """Acknowledge only event IDs delivered to the trusted host sink."""
        return await asyncio.to_thread(self._native.ack_audit, tenant_id, event_ids)

    async def audit_health(self) -> AuditHealth:
        return AuditHealth(*await asyncio.to_thread(self._native.audit_health))

    async def registered_tool_definition(self, tool_id: str) -> RegisteredToolDefinition:
        """Read the registered model-facing contract fields without dispatch authority."""
        raw = await asyncio.to_thread(self._native.registered_tool_definition, tool_id)
        registered_id, name, description, schema = raw
        return RegisteredToolDefinition(registered_id, name, description, json.loads(schema))

    async def validate_framework_json(self, arguments: str) -> None:
        """Reject unsafe raw model JSON before framework parsing can normalize it."""
        await asyncio.to_thread(self._native.validate_framework_json, arguments.encode("utf-8"))

    async def _mcp_credentials(self, server: _McpServer, deadline: float | None = None) -> dict[str, str]:
        from .adapters.mcp import McpTransportError, validate_credentials

        submission = server.credentials.submit(server.config.credential_provider)
        if submission is None:
            raise McpTransportError("CREDENTIAL_OVERLOADED")
        budget = server.config.credential_timeout_ms / 1000
        if deadline is not None:
            budget = min(budget, self._remaining(deadline))
        try:
            supplied = await wait_future(submission, budget)
            return validate_credentials(supplied)
        except asyncio.CancelledError:
            raise
        except Exception:  # noqa: BLE001 - provider may include credentials in its error
            raise McpTransportError("CREDENTIAL_UNAVAILABLE") from None

    @staticmethod
    def _mcp_definition(tool: Any) -> bytes:
        data = tool.model_dump(by_alias=True, exclude_none=True)
        definition = {
            "name": data["name"], "input_schema": data["inputSchema"],
            "output_schema": data.get("outputSchema"),
            "description": data.get("description"), "title": data.get("title"),
            "annotations": data.get("annotations"),
        }
        return json.dumps(definition, ensure_ascii=False, allow_nan=False,
                          separators=(",", ":")).encode()

    @staticmethod
    def _mcp_header_declarations(schema: Any) -> tuple[tuple[str, str], ...]:
        declarations: list[tuple[str, str]] = []

        def walk(node: Any, path: str) -> None:
            if not isinstance(node, dict):
                return
            suffix = node.get("x-mcp-header")
            if isinstance(suffix, str):
                declarations.append((path, "Mcp-Param-" + suffix))
            properties = node.get("properties")
            if isinstance(properties, dict):
                for name, child in properties.items():
                    escaped = str(name).replace("~", "~0").replace("/", "~1")
                    walk(child, path + "/" + escaped)

        walk(schema, "")
        return tuple(declarations)

    @staticmethod
    def _mcp_mirrored_headers(arguments: dict[str, Any],
                              declarations: tuple[tuple[str, str], ...]) -> dict[str, str]:
        headers: dict[str, str] = {}
        for pointer, name in declarations:
            value: Any = arguments
            for segment in pointer.split("/")[1:]:
                decoded = segment.replace("~1", "/").replace("~0", "~")
                if not isinstance(value, dict) or decoded not in value:
                    value = None
                    break
                value = value[decoded]
            if value is None:
                continue
            if isinstance(value, bool):
                headers[name] = "true" if value else "false"
            elif isinstance(value, (str, int)):
                headers[name] = str(value)
        return headers

    @staticmethod
    def _mcp_trusted_config(config: McpServerConfig, policy: McpToolPolicy) -> bytes:
        value = {
            "server_id": config.server_id,
            "target_identifier": config.target_identifier,
            "owner": config.owner,
            "contract_version": config.contract_version,
            "effect": policy.effect,
            "failure_semantics": policy.failure_semantics,
            "idempotency": asdict(policy.idempotency),
            "retry_policy": asdict(policy.retry_policy),
            "max_execution_time_ms": policy.max_execution_time_ms,
            "max_output_bytes": policy.max_output_bytes,
            "scope_key_fn_identifier": DEFAULT_SCOPE_IDENTIFIER,
            "allowed_headers": sorted(config.allowed_headers),
        }
        return json.dumps(value, ensure_ascii=False, allow_nan=False,
                          separators=(",", ":")).encode()

    @staticmethod
    def _mcp_policy_bridge(config: McpServerConfig, encoded: dict[str, Any]
                           ) -> Callable[[str, str], str] | None:
        callback = config.policy
        if callback is None:
            return None
        fields = dict(encoded)
        fields["idempotency"] = Idempotency(**fields["idempotency"])
        fields["retry_policy"] = RetryPolicy(**fields["retry_policy"])
        contract = ToolContract(**fields)

        def bridge(context_json: str, arguments_json: str) -> str:
            data: dict[str, Any] = json.loads(context_json)
            trusted = HostContext(data["principal_id"], data["agent_id"],
                                  data["tenant_id"], data["metadata"],
                                  intent_id=data.get("intent_id"),
                                  session_id=data.get("session_id"),
                                  correlation_id=data.get("correlation_id"))
            validated: dict[str, Any] = json.loads(arguments_json)
            return callback(trusted, contract, validated, trusted.metadata)

        return bridge

    async def register_mcp_server(self, config: McpServerConfig) -> tuple[str, ...]:
        """Discover tools from one trusted server; each needs an initial review pin."""
        from .adapters.mcp import McpTransportError, validate_endpoint

        if not isinstance(config, McpServerConfig):
            raise _invalid_contract()
        for value in (config.server_id, config.tenant_id, config.target_identifier,
                      config.owner, config.contract_version):
            if not value or not value.strip():
                raise _invalid_contract()
        if "/" in config.server_id or not config.allowed_principals or not config.allowed_reviewers:
            raise _invalid_contract()
        if not callable(config.credential_provider) or config.server_id in self._mcp_servers:
            raise _invalid_contract()
        if ((config.policy is None and config.policy_version is not None) or
                (config.policy is not None and
                 (not callable(config.policy) or not config.policy_version)) or
                not 1 <= config.policy_timeout_ms <= 60_000 or
                not 1 <= config.policy_workers <= 64 or
                any(not approver.strip() for approver in config.allowed_approvers)):
            raise _invalid_contract()
        try:
            validate_endpoint(config.endpoint)
            if not 1 <= config.discovery_cache_ms <= 3_600_000:
                raise McpTransportError("INVALID_CACHE_LIMIT")
            scheduler = BoundedPreflight(config.credential_workers, config.credential_waiting)
        except (McpTransportError, ValueError):
            raise _invalid_contract() from None
        server = _McpServer(config, scheduler)
        try:
            discovered = await self._refresh_mcp_server(server)
        except asyncio.CancelledError:
            raise
        except BaseException:  # noqa: BLE001 - SDK failures may include untrusted text
            raise _invalid_contract() from None
        self._mcp_servers[config.server_id] = server
        return discovered

    async def _refresh_mcp_server(self, server: _McpServer, *,
                                  skip_if_fresh: bool = False) -> tuple[str, ...]:
        acquisition = asyncio.create_task(asyncio.to_thread(server.refresh_lock.acquire))
        try:
            await asyncio.shield(acquisition)
        except asyncio.CancelledError:
            await self._settle(acquisition)
            server.refresh_lock.release()
            raise
        try:
            if skip_if_fresh and time.monotonic() < server.cached_until:
                return tuple(server.config.server_id + "/" + name
                             for name in sorted(server.discovered_names))
            return await self._refresh_mcp_server_locked(server)
        finally:
            server.refresh_lock.release()

    async def _refresh_mcp_server_locked(self, server: _McpServer) -> tuple[str, ...]:
        from .adapters.mcp import McpTransportError, sdk_client

        config = server.config
        credentials = await self._mcp_credentials(server)
        async with sdk_client(config.endpoint, credentials, config.wire_response_bytes,
                              allow_legacy=config.allow_legacy, proxy_url=config.proxy_url,
                              test_loopback=False) as (client, guard):
            listing = await client.list_tools(cache_mode="refresh")
            if guard.blocked_reason is not None:
                raise McpTransportError(guard.blocked_reason)
            version = str(client.protocol_version)
        ids: list[str] = []
        names: set[str] = set()
        for tool in listing.tools:
            name: str = tool.name
            if name in names:
                raise _invalid_contract()
            names.add(name)
        pins: dict[str, McpContractPin] = {}
        headers_by_name: dict[str, tuple[tuple[str, str], ...]] = {}
        definitions_by_name: dict[str, bytes] = {}
        for tool in listing.tools:
            name = tool.name
            policy = config.tool_policies.get(name, McpToolPolicy())
            definition = self._mcp_definition(tool)
            definitions_by_name[name] = definition
            header_declarations = self._mcp_header_declarations(
                tool.model_dump(by_alias=True, exclude_none=True).get("inputSchema"))
            trusted = self._mcp_trusted_config(config, policy)
            encoded = await asyncio.to_thread(self._native.make_mcp_contract, definition, trusted)
            contract: dict[str, Any] = json.loads(encoded)
            tool_id: str = contract["id"]
            operation = (self._native.replace_mcp_contract if tool_id in self._mcp_tools
                         else self._native.register_mcp_contract)
            bridge = self._mcp_policy_bridge(config, contract)
            hashes = await asyncio.to_thread(operation, encoded,
                sorted(config.allowed_principals), sorted(config.allowed_headers),
                bridge, config.policy_version,
                [(config.tenant_id, sorted(config.allowed_approvers))]
                if config.allowed_approvers else None,
                config.policy_timeout_ms, config.policy_workers)
            await asyncio.to_thread(self._native.configure_mcp_review, config.tenant_id,
                tool_id, sorted(config.allowed_reviewers), config.structural_drift_policy,
                config.semantic_drift_policy, config.development_profile)
            await asyncio.to_thread(self._native.set_mcp_protocol_version,
                                    config.tenant_id, tool_id, version)
            pin = McpContractPin(*hashes, config.contract_version)
            await asyncio.to_thread(self._native.observe_mcp_contract,
                                    config.tenant_id, tool_id, pin.as_tuple())
            pins[tool_id] = pin
            headers_by_name[name] = header_declarations
            ids.append(tool_id)
        for tool_id, pin in pins.items():
            self._mcp_tools[tool_id] = server
            self._mcp_pins[tool_id] = pin
        server.protocol_version = version
        server.discovered_names = frozenset(names)
        server.tool_headers = headers_by_name
        server.tool_definitions = definitions_by_name
        observed_ttl = getattr(listing, "ttl_ms", None)
        ttl_ms = (min(config.discovery_cache_ms, observed_ttl)
                  if isinstance(observed_ttl, int) and observed_ttl >= 0
                  else config.discovery_cache_ms)
        server.cached_until = time.monotonic() + ttl_ms / 1000
        return tuple(ids)

    async def diff(self, tool_id: str, tenant_id: str) -> McpDriftDiff | None:
        raw = await asyncio.to_thread(self._native.diff_mcp_contract, tenant_id, tool_id)
        if raw is None:
            return None
        return McpDriftDiff(*raw[:5], McpContractPin(*raw[5]), McpContractPin(*raw[6]))

    def observed_mcp_pin(self, tool_id: str) -> McpContractPin | None:
        """Return the exact observed hashes for a trusted host review UI."""
        return self._mcp_pins.get(tool_id)

    async def review(self, tool_id: str, reviewer: HostContext,
                     expected: McpContractPin | None,
                     observed: McpContractPin) -> bool:
        return await asyncio.to_thread(self._native.review_mcp_contract,
            reviewer.tenant_id, tool_id, reviewer.principal_id,
            expected.as_tuple() if expected is not None else None, observed.as_tuple())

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
                                      data["tenant_id"], data["metadata"],
                                      intent_id=data.get("intent_id"),
                                      session_id=data.get("session_id"),
                                      correlation_id=data.get("correlation_id"))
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

    async def _mcp_attempt(self, permit: Any, server: _McpServer,
                           tool_id: str, arguments: dict[str, Any],
                           credentials: Mapping[str, str], deadline: float,
                           delivery_key: str | None) -> tuple[str, int | None, int | None, Any | None]:
        from .adapters.mcp import sdk_client, verified_protocol_code

        policy = server.config.tool_policies.get(tool_id.split("/", 1)[1], McpToolPolicy())
        sent = dict(arguments)
        meta: dict[str, Any] | None = None
        mode = policy.idempotency.mode
        parameter = policy.idempotency.parameter
        if delivery_key is not None and parameter is not None:
            if mode == "ARGUMENT":
                sent[parameter] = delivery_key
            elif mode == "META":
                meta = {parameter: delivery_key}
        guard: Any | None = None
        try:
            async with sdk_client(server.config.endpoint, credentials,
                                  server.config.wire_response_bytes,
                                  allow_legacy=server.config.allow_legacy,
                                  proxy_url=server.config.proxy_url,
                                  test_loopback=False) as (client, guard):
                listing = await client.list_tools(cache_mode="refresh")
                name = tool_id.split("/", 1)[1]
                expected = (server.tool_definitions or {}).get(name)
                observed = next((self._mcp_definition(tool) for tool in listing.tools
                                 if tool.name == name), None)
                if expected is None or observed != expected:
                    return "PROVEN_LOCAL_BEFORE_WRITE", None, None, None
                if guard.blocked_reason is not None:
                    return "PROVEN_LOCAL_BEFORE_WRITE", None, None, None
                guard.permit_armed = True
                if server.tool_headers is not None:
                    declarations = server.tool_headers.get(tool_id.split("/", 1)[1], ())
                    guard.mirrored_headers = self._mcp_mirrored_headers(sent, declarations)
                if delivery_key is not None and parameter is not None and mode == "HEADER":
                    guard.delivery_header = (parameter, delivery_key)
                # The high-level Client.call_tool drives input-required rounds
                # automatically. v1 must inspect the first leg and refuse it.
                result = await client.session.call_tool(name, sent,
                    read_timeout_seconds=self._remaining(deadline), meta=meta,
                    allow_input_required=True)
                if guard.blocked_reason is not None:
                    return "TRANSPORT_INTERRUPTED", None, None, None
                if getattr(result, "result_type", None) == "input_required":
                    return "UNEXPECTED_INPUT_REQUIRED", None, None, None
                if getattr(result, "result_type", None) != "complete":
                    return "UNLISTED_PROTOCOL_ERROR", None, None, None
                if result.is_error:
                    return "TOOL_ERROR", None, None, None
                return "TOOL_SUCCESS", None, None, result.model_dump(by_alias=True, exclude_none=True)
        except asyncio.CancelledError:
            raise
        except BaseException as error:  # noqa: BLE001 - SDK exceptions can contain untrusted remote text
            if guard is None or not guard.tool_request_seen:
                return "PROVEN_LOCAL_BEFORE_WRITE", None, None, None
            if guard.wire_limit_exceeded:
                return "INCOMPLETE_WIRE_LIMIT", None, None, None
            if guard.tool_http_status is not None:
                status = guard.tool_http_status
                code = verified_protocol_code(error)
                if status in {401, 403} or (status < 500 and code in {-32020, -32601}):
                    return "VERIFIED_SERVER_REJECTION", status, code, None
                return "HTTP_STATUS", status, None, None
            return "TRANSPORT_INTERRUPTED", None, None, None

    async def _finish_mcp(self, permit: Any, evidence: str,
                          status: int | None = None,
                          protocol_code: int | None = None,
                          withheld_reason: str | None = None) -> Any:
        task = asyncio.create_task(asyncio.to_thread(self._native.finalize_mcp,
            permit, evidence, status, protocol_code,
            withheld_reason is not None, withheld_reason))
        return await self._settle(task)

    async def _mcp_retry_once(self, previous: Any, prior_result: Any,
                              server: _McpServer, tool_id: str,
                              arguments: dict[str, Any], encoded: bytes,
                              scope: str, context: HostContext, metadata: bytes,
                              credentials: Mapping[str, str], deadline: float,
                              output_bytes: int) -> tuple[InvocationResult, bool]:
        if prior_result.retry_decision != "ALLOW_RETRY" or self._remaining(deadline) <= 0:
            return _result(prior_result, None), False
        delay = min(secrets.randbelow(51) / 1000, self._remaining(deadline) / 2)
        if delay > 0:
            try:
                await asyncio.sleep(delay)
            except asyncio.CancelledError:
                return _result(prior_result, None), False
        try:
            retry = await asyncio.to_thread(self._native.authorize_mcp_retry, previous,
                encoded, scope, context.principal_id, context.agent_id, context.tenant_id,
                metadata, context.intent_id, context.session_id, context.correlation_id)
        except Exception:  # noqa: BLE001 - no retry permit means no new network write
            return _result(prior_result, None), False
        delivery_key = await asyncio.to_thread(self._native.mcp_delivery_key, retry)
        await asyncio.to_thread(self._native.consume, retry)
        attempt = asyncio.create_task(self._mcp_attempt(retry, server, tool_id, arguments,
            credentials, deadline, delivery_key))
        try:
            evidence, status, protocol_code, value = await asyncio.wait_for(asyncio.shield(attempt),
                                                               self._remaining(deadline))
        except (TimeoutError, asyncio.CancelledError) as error:
            attempt.add_done_callback(lambda _finished: self._admission.release(tool_id))
            kind = "CALLER_TIMEOUT" if isinstance(error, TimeoutError) else "CALLER_CANCELLED"
            result = await self._finish_mcp(retry, kind)
            return _result(result, None), True
        if evidence == "TOOL_SUCCESS":
            loop = asyncio.get_running_loop()
            normalized_future = loop.run_in_executor(self._output_workers, normalize, value, output_bytes)
            try:
                normalized, reason = await asyncio.wait_for(asyncio.shield(normalized_future),
                                                                self._remaining(deadline))
            except (TimeoutError, asyncio.CancelledError):
                normalized, reason = None, "OUTPUT_NORMALIZATION_TIMEOUT"
            result = await self._finish_mcp(retry, evidence, withheld_reason=reason)
            return _result(result, normalized), False
        result = await self._finish_mcp(retry, evidence, status, protocol_code)
        return _result(result, None), False

    async def _run(self, tool_id: str, arguments: dict[str, Any], context: HostContext,
                   invocation_id: str | None = None, token: str | None = None,
                   entry: float | None = None,
                   initial_deadline: float | None = None) -> InvocationResult:
        if entry is None:
            entry = time.monotonic()
        if not isinstance(arguments, dict):
            raise _invalid()
        deadline = (initial_deadline if initial_deadline is not None
                    else self._deadline(context, None, entry))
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
        if contract_ms is not None:
            deadline = min(deadline, entry + contract_ms / 1000)
        if self._remaining(deadline) == 0:
            return await self._stop(tool_id, context, "DEADLINE_EXCEEDED")
        registered = self._tools.get(tool_id)
        mcp_server = self._mcp_tools.get(tool_id)

        def preflight_job() -> tuple[Any, str]:
            if invocation_id is None:
                validation = self._native.validate_tool(tool_id, encoded,
                    context.principal_id, context.agent_id, context.tenant_id)
                if validation is not None:
                    return validation, ""
            if registered is None and mcp_server is None:
                if invocation_id is None:
                    raise RuntimeError("native and Python tool registries differ")
                decision = self._native.preflight_resume(invocation_id, token or "", encoded, "",
                    context.principal_id, context.agent_id, context.tenant_id, metadata,
                    context.intent_id, context.session_id, context.correlation_id)
                return decision, ""
            scope = (self._scope(registered, json.loads(encoded), context)
                     if registered is not None else "default-principal\x00" + context.principal_id)
            if invocation_id is None:
                decision = self._native.preflight(tool_id, encoded, scope,
                    context.principal_id, context.agent_id, context.tenant_id, metadata,
                    context.intent_id, context.session_id, context.correlation_id)
            else:
                decision = self._native.preflight_resume(invocation_id, token or "", encoded, scope,
                    context.principal_id, context.agent_id, context.tenant_id, metadata,
                    context.intent_id, context.session_id, context.correlation_id)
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
            credentials: dict[str, str] | None = None
            if mcp_server is not None:
                try:
                    credentials = await self._mcp_credentials(mcp_server, deadline)
                except asyncio.CancelledError:
                    return await self._stop(tool_id, context, "CANCELLED_PRE_DISPATCH", preflight)
                except Exception:  # noqa: BLE001 - credential provider errors are redacted
                    return await self._stop(tool_id, context, "CREDENTIAL_UNAVAILABLE", preflight)
            final = asyncio.create_task(asyncio.to_thread(self._native.finish_preflight,
                preflight, lease, encoded, scope, context.principal_id, context.agent_id,
                context.tenant_id, int(self._remaining(deadline) * 1000), metadata, token,
                context.intent_id, context.session_id, context.correlation_id))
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
                if mcp_server is not None:
                    evidence = "CALLER_CANCELLED" if interrupted == "CANCELLED_AFTER_DISPATCH" else "CALLER_TIMEOUT"
                    native = await self._finish_mcp(permit, evidence)
                else:
                    native = await self._finish(permit, interrupted or "UNKNOWN_AFTER_DISPATCH")
                return _result(native, None)
            delivery_key = (await asyncio.to_thread(self._native.mcp_delivery_key, permit)
                            if mcp_server is not None else None)
            operation: asyncio.Task[Any]
            if mcp_server is not None:
                operation = asyncio.create_task(self._mcp_attempt(permit, mcp_server, tool_id,
                    json.loads(encoded), cast(dict[str, str], credentials), deadline, delivery_key))
            else:
                operation = asyncio.create_task(self._execute(permit, cast(_Registered, registered), json.loads(encoded)))
            try:
                outcome = await asyncio.wait_for(asyncio.shield(operation), self._remaining(deadline))
            except (TimeoutError, asyncio.CancelledError) as error:
                release_later = True
                operation.add_done_callback(lambda _finished: self._admission.release(tool_id))
                if mcp_server is not None:
                    evidence = "CALLER_TIMEOUT" if isinstance(error, asyncio.TimeoutError) else "CALLER_CANCELLED"
                    native = await self._finish_mcp(permit, evidence)
                else:
                    native = await self._finish(permit, "UNKNOWN_AFTER_DISPATCH" if isinstance(error, asyncio.TimeoutError) else "CANCELLED_AFTER_DISPATCH")
                return _result(native, None)
            if mcp_server is not None:
                evidence, status, protocol_code, value = outcome
                if evidence == "TOOL_SUCCESS":
                    loop = asyncio.get_running_loop()
                    output_future = loop.run_in_executor(self._output_workers, normalize, value, output_bytes)
                    try:
                        normalized, mcp_reason = await asyncio.wait_for(asyncio.shield(output_future), self._remaining(deadline))
                    except (TimeoutError, asyncio.CancelledError):
                        normalized, mcp_reason = None, "OUTPUT_NORMALIZATION_TIMEOUT"
                    native = await self._finish_mcp(permit, evidence, withheld_reason=mcp_reason)
                    return _result(native, normalized)
                native = await self._finish_mcp(permit, evidence, status, protocol_code)
                retried, release_later = await self._mcp_retry_once(
                    permit, native, mcp_server, tool_id, json.loads(encoded), encoded,
                    scope, context, metadata, cast(dict[str, str], credentials),
                    deadline, output_bytes)
                return retried
            state, value = outcome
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
        entry = time.monotonic()
        deadline = self._deadline(context, None, entry)
        server = self._mcp_tools.get(tool_id)
        if server is not None:
            if context.tenant_id != server.config.tenant_id:
                return await self._stop(tool_id, context, "CREDENTIAL_UNAVAILABLE")
            destructive = (server.config.destructive_refresh and
                server.config.tool_policies.get(tool_id.split("/", 1)[1], McpToolPolicy()).effect == "DESTRUCTIVE")
            if time.monotonic() >= server.cached_until or destructive:
                try:
                    await asyncio.wait_for(
                        self._refresh_mcp_server(server, skip_if_fresh=not destructive),
                        self._remaining(deadline))
                except TimeoutError:
                    return await self._stop(tool_id, context, "DEADLINE_EXCEEDED")
                except asyncio.CancelledError:
                    return await self._stop(tool_id, context, "CANCELLED_PRE_DISPATCH")
                except Exception:  # noqa: BLE001 - SDK errors may contain untrusted values
                    return await self._stop(tool_id, context, "CREDENTIAL_UNAVAILABLE")
            if tool_id.split("/", 1)[1] not in server.discovered_names:
                return await self._stop(tool_id, context, "CREDENTIAL_UNAVAILABLE")
        return await self._run(tool_id, arguments, context, entry=entry,
                               initial_deadline=deadline)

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
