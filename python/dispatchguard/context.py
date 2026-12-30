"""Immutable trusted host context and MCP control-plane values."""

from __future__ import annotations

from collections.abc import Callable, Mapping
from dataclasses import dataclass, field
from datetime import datetime
from types import MappingProxyType
from typing import Any, Literal

from .contract import Effect, FailureSemantics, Idempotency, RetryPolicy, ToolContract


@dataclass(frozen=True)
class HostContext:
    principal_id: str
    agent_id: str
    tenant_id: str
    metadata: Mapping[str, Any] = field(default_factory=dict)
    deadline: datetime | None = None
    intent_id: str | None = None
    session_id: str | None = None
    correlation_id: str | None = None


@dataclass(frozen=True)
class McpToolPolicy:
    effect: Effect = "UNKNOWN"
    failure_semantics: FailureSemantics = "UNKNOWN"
    idempotency: Idempotency = field(default_factory=Idempotency)
    retry_policy: RetryPolicy = field(default_factory=RetryPolicy)
    max_execution_time_ms: int | None = None
    max_output_bytes: int | None = None


@dataclass(frozen=True)
class McpServerConfig:
    server_id: str
    tenant_id: str
    endpoint: str
    target_identifier: str
    allowed_principals: frozenset[str]
    allowed_reviewers: frozenset[str]
    credential_provider: Callable[[], Mapping[str, str]]
    policy: Callable[[HostContext, ToolContract, dict[str, Any], Mapping[str, Any]], str] | None = None
    policy_version: str | None = None
    allowed_approvers: frozenset[str] = frozenset()
    policy_timeout_ms: int = 250
    policy_workers: int = 4
    owner: str = "host"
    contract_version: str = "1"
    allowed_headers: frozenset[tuple[str, str]] = frozenset()
    tool_policies: Mapping[str, McpToolPolicy] = field(default_factory=dict)
    structural_drift_policy: Literal["REJECT", "REQUIRE_REVIEW", "ACCEPT_WITH_AUDIT"] = "REJECT"
    semantic_drift_policy: Literal["REJECT", "REQUIRE_REVIEW", "ACCEPT_WITH_AUDIT"] = "REQUIRE_REVIEW"
    development_profile: bool = False
    allow_legacy: bool = True
    proxy_url: str | None = None
    wire_response_bytes: int = 4_194_304
    credential_timeout_ms: int = 500
    credential_workers: int = 4
    credential_waiting: int = 16
    discovery_cache_ms: int = 30_000
    destructive_refresh: bool = True

    def __post_init__(self) -> None:
        object.__setattr__(self, "allowed_principals", frozenset(self.allowed_principals))
        object.__setattr__(self, "allowed_reviewers", frozenset(self.allowed_reviewers))
        object.__setattr__(self, "allowed_approvers", frozenset(self.allowed_approvers))
        object.__setattr__(self, "allowed_headers", frozenset(self.allowed_headers))
        object.__setattr__(self, "tool_policies", MappingProxyType(dict(self.tool_policies)))


@dataclass(frozen=True)
class McpContractPin:
    server_structural_hash: str
    server_semantic_hash: str
    local_contract_hash: str
    contract_version: str

    def as_tuple(self) -> tuple[str, str, str, str]:
        return (self.server_structural_hash, self.server_semantic_hash,
                self.local_contract_hash, self.contract_version)


@dataclass(frozen=True)
class McpDriftDiff:
    structural_changed: bool
    semantic_changed: bool
    local_changed: bool
    version_changed: bool
    decision: str
    pinned: McpContractPin
    observed: McpContractPin


@dataclass(frozen=True)
class AuditDelivery:
    event_id: str
    redacted_event: Mapping[str, Any]


@dataclass(frozen=True)
class AuditHealth:
    pending_events: int
    pending_encrypted_bytes: int
    capacity_bytes: int
    delivery_degraded: bool
