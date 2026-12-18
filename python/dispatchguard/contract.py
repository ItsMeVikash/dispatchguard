"""Trusted contract data carriers; Rust owns validation and fingerprints."""

from __future__ import annotations

from collections.abc import Mapping
from dataclasses import dataclass, field
from typing import Literal

SourceType = Literal["PYTHON_CALLABLE", "MCP"]
Effect = Literal["READ_ONLY", "WRITE", "DESTRUCTIVE", "UNKNOWN"]
FailureSemantics = Literal["ATOMIC", "UNKNOWN"]
IdempotencyMode = Literal["NONE", "HEADER", "META", "ARGUMENT"]
IdempotencyGuarantee = Literal["NONE", "PROVIDER_ENFORCED"]
DEFAULT_SCOPE_IDENTIFIER = "DEFAULT_PER_PRINCIPAL"


@dataclass(frozen=True)
class Idempotency:
    mode: IdempotencyMode = "NONE"
    parameter: str | None = None
    guarantee: IdempotencyGuarantee = "NONE"
    window_ms: int | None = None


@dataclass(frozen=True)
class RetryPolicy:
    allow_proven_pre_dispatch: bool = False
    allow_atomic_reported_failure: bool = False
    allow_read_only_unknown: bool = False


@dataclass(frozen=True, repr=False)
class ToolContract:
    id: str
    name: str
    source_type: SourceType
    source_id: str
    contract_version: str
    owner: str
    input_schema: bool | Mapping[str, object]
    output_schema: bool | Mapping[str, object] | None = None
    description: str | None = None
    title: str | None = None
    annotations: Mapping[str, object] | None = None
    structural_extensions: Mapping[str, object] = field(default_factory=dict)
    metadata: Mapping[str, object] | None = None
    effect: Effect = "UNKNOWN"
    failure_semantics: FailureSemantics = "UNKNOWN"
    idempotency: Idempotency = field(default_factory=Idempotency)
    retry_policy: RetryPolicy = field(default_factory=RetryPolicy)
    max_execution_time_ms: int | None = None
    max_output_bytes: int | None = None
    scope_key_fn_identifier: str = DEFAULT_SCOPE_IDENTIFIER

    def __repr__(self) -> str:
        return "ToolContract([REDACTED])"


@dataclass(frozen=True)
class ContractHashes:
    server_structural_hash: str
    server_semantic_hash: str
    local_contract_hash: str
