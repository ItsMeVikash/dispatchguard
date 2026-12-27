//! Trusted developer-owned tool contracts.

use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;
use std::fmt;
use thiserror::Error;

use crate::schema::{CompiledSchema, MAX_JSON_DEPTH, MAX_SCHEMA_BYTES};
use crate::state::{Effect, FailureSemantics, ToolId};
use crate::strict_json::parse_bounded_json;

pub const DEFAULT_SCOPE_IDENTIFIER: &str = "DEFAULT_PER_PRINCIPAL";
const MAX_SAFE_INTEGER: u64 = 9_007_199_254_740_991;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ContractError {
    #[error("invalid tool contract")]
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SourceType {
    PythonCallable,
    Mcp,
}

impl SourceType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PythonCallable => "PYTHON_CALLABLE",
            Self::Mcp => "MCP",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ContractEffect {
    ReadOnly,
    Write,
    Destructive,
    #[default]
    Unknown,
}

impl From<ContractEffect> for Effect {
    fn from(value: ContractEffect) -> Self {
        match value {
            ContractEffect::ReadOnly => Self::ReadOnly,
            ContractEffect::Write => Self::Write,
            ContractEffect::Destructive => Self::Destructive,
            ContractEffect::Unknown => Self::Unknown,
        }
    }
}

impl ContractEffect {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "READ_ONLY",
            Self::Write => "WRITE",
            Self::Destructive => "DESTRUCTIVE",
            Self::Unknown => "UNKNOWN",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ContractFailureSemantics {
    Atomic,
    #[default]
    Unknown,
}

impl From<ContractFailureSemantics> for FailureSemantics {
    fn from(value: ContractFailureSemantics) -> Self {
        match value {
            ContractFailureSemantics::Atomic => Self::Atomic,
            ContractFailureSemantics::Unknown => Self::Unknown,
        }
    }
}

impl ContractFailureSemantics {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Atomic => "ATOMIC",
            Self::Unknown => "UNKNOWN",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IdempotencyMode {
    None,
    Header,
    Meta,
    Argument,
}

impl IdempotencyMode {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::Header => "HEADER",
            Self::Meta => "META",
            Self::Argument => "ARGUMENT",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum IdempotencyGuarantee {
    None,
    ProviderEnforced,
}

impl IdempotencyGuarantee {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::ProviderEnforced => "PROVIDER_ENFORCED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Idempotency {
    pub mode: IdempotencyMode,
    #[serde(default)]
    pub parameter: Option<String>,
    pub guarantee: IdempotencyGuarantee,
    #[serde(default)]
    pub window_ms: Option<u64>,
}

impl Default for Idempotency {
    fn default() -> Self {
        Self {
            mode: IdempotencyMode::None,
            parameter: None,
            guarantee: IdempotencyGuarantee::None,
            window_ms: None,
        }
    }
}

impl Idempotency {
    fn valid(&self) -> bool {
        let mode_valid = match self.mode {
            IdempotencyMode::None => self.parameter.is_none(),
            IdempotencyMode::Header | IdempotencyMode::Meta | IdempotencyMode::Argument => {
                self.parameter.as_ref().is_some_and(|value| nonempty(value))
            }
        };
        let guarantee_valid = match self.guarantee {
            IdempotencyGuarantee::None => self.window_ms.is_none(),
            IdempotencyGuarantee::ProviderEnforced => {
                self.mode != IdempotencyMode::None
                    && self.window_ms.is_some_and(positive_safe_integer)
            }
        };
        mode_valid && guarantee_valid
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct RetryPolicy {
    pub allow_proven_pre_dispatch: bool,
    pub allow_atomic_reported_failure: bool,
    pub allow_read_only_unknown: bool,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawToolContract {
    id: String,
    name: String,
    source_type: SourceType,
    source_id: String,
    contract_version: String,
    owner: String,
    input_schema: Value,
    #[serde(default)]
    output_schema: Option<Value>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    annotations: Option<Value>,
    #[serde(default)]
    structural_extensions: Option<Value>,
    #[serde(default)]
    metadata: Option<Value>,
    #[serde(default)]
    effect: ContractEffect,
    #[serde(default)]
    failure_semantics: ContractFailureSemantics,
    #[serde(default)]
    idempotency: Idempotency,
    #[serde(default)]
    retry_policy: RetryPolicy,
    #[serde(default)]
    max_execution_time_ms: Option<u64>,
    #[serde(default)]
    max_output_bytes: Option<u64>,
    #[serde(default)]
    scope_key_fn_identifier: Option<String>,
}

#[derive(Clone)]
pub struct ToolContract {
    pub(crate) id: ToolId,
    pub(crate) name: String,
    pub(crate) source_type: SourceType,
    pub(crate) source_id: String,
    pub(crate) contract_version: String,
    pub(crate) owner: String,
    pub(crate) input_schema: Value,
    pub(crate) output_schema: Option<Value>,
    pub(crate) description: Option<String>,
    pub(crate) title: Option<String>,
    pub(crate) annotations: Option<Value>,
    pub(crate) structural_extensions: Value,
    pub(crate) metadata: Option<Value>,
    pub(crate) effect: ContractEffect,
    pub(crate) failure_semantics: ContractFailureSemantics,
    pub(crate) idempotency: Idempotency,
    pub(crate) retry_policy: RetryPolicy,
    pub(crate) max_execution_time_ms: Option<u64>,
    pub(crate) max_output_bytes: Option<u64>,
    pub(crate) scope_key_fn_identifier: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpToolDefinition {
    pub name: String,
    pub input_schema: Value,
    pub output_schema: Option<Value>,
    pub description: Option<String>,
    pub title: Option<String>,
    pub annotations: Option<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrustedMcpContractConfig {
    pub server_id: String,
    pub target_identifier: String,
    pub owner: String,
    pub contract_version: String,
    pub effect: ContractEffect,
    pub failure_semantics: ContractFailureSemantics,
    pub idempotency: Idempotency,
    pub retry_policy: RetryPolicy,
    pub max_execution_time_ms: Option<u64>,
    pub max_output_bytes: Option<u64>,
    pub scope_key_fn_identifier: String,
    pub allowed_headers: HashSet<(String, String)>,
}

impl fmt::Debug for ToolContract {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ToolContract([REDACTED])")
    }
}

impl ToolContract {
    /// Encode a validated contract for the trusted host API. Never use this
    /// representation in audit events, journal rows, or model-visible errors.
    pub fn to_json(&self) -> Result<Vec<u8>, ContractError> {
        serde_json::to_vec(&serde_json::json!({
            "id": self.id.0,
            "name": self.name,
            "source_type": self.source_type.as_str(),
            "source_id": self.source_id,
            "contract_version": self.contract_version,
            "owner": self.owner,
            "input_schema": self.input_schema,
            "output_schema": self.output_schema,
            "description": self.description,
            "title": self.title,
            "annotations": self.annotations,
            "structural_extensions": self.structural_extensions,
            "metadata": self.metadata,
            "effect": self.effect.as_str(),
            "failure_semantics": self.failure_semantics.as_str(),
            "idempotency": {
                "mode": self.idempotency.mode.as_str(),
                "parameter": self.idempotency.parameter,
                "guarantee": self.idempotency.guarantee.as_str(),
                "window_ms": self.idempotency.window_ms,
            },
            "retry_policy": {
                "allow_proven_pre_dispatch": self.retry_policy.allow_proven_pre_dispatch,
                "allow_atomic_reported_failure": self.retry_policy.allow_atomic_reported_failure,
                "allow_read_only_unknown": self.retry_policy.allow_read_only_unknown,
            },
            "max_execution_time_ms": self.max_execution_time_ms,
            "max_output_bytes": self.max_output_bytes,
            "scope_key_fn_identifier": self.scope_key_fn_identifier,
        }))
        .map_err(|_| ContractError::Invalid)
    }

    /// Classify untrusted discovery through a trusted server and routing policy.
    pub fn from_mcp_discovery(
        definition: McpToolDefinition,
        trusted: &TrustedMcpContractConfig,
    ) -> Result<Self, ContractError> {
        if !nonempty(&trusted.server_id)
            || trusted.server_id.contains('/')
            || !nonempty(&trusted.target_identifier)
            || !nonempty(&definition.name)
        {
            return Err(ContractError::Invalid);
        }
        CompiledSchema::compile_mcp(&definition.input_schema, &trusted.allowed_headers)
            .map_err(|_| ContractError::Invalid)?;
        let mut public_input_schema = definition.input_schema.clone();
        let mut delivery_schema = None;
        if trusted.idempotency.mode == IdempotencyMode::Argument {
            let parameter = trusted
                .idempotency
                .parameter
                .as_deref()
                .ok_or(ContractError::Invalid)?;
            let schema = public_input_schema
                .as_object_mut()
                .ok_or(ContractError::Invalid)?;
            let properties = schema
                .get_mut("properties")
                .and_then(Value::as_object_mut)
                .ok_or(ContractError::Invalid)?;
            if properties.remove(parameter).is_none() {
                return Err(ContractError::Invalid);
            }
            if let Some(required) = schema.get_mut("required").and_then(Value::as_array_mut) {
                required.retain(|entry| entry.as_str() != Some(parameter));
            }
            delivery_schema = Some(definition.input_schema.clone());
            CompiledSchema::compile_mcp(&public_input_schema, &trusted.allowed_headers)
                .map_err(|_| ContractError::Invalid)?;
        }
        if let Some(output) = &definition.output_schema {
            CompiledSchema::compile(output).map_err(|_| ContractError::Invalid)?;
        }
        let mut routing_headers: Vec<_> = trusted.allowed_headers.iter().collect();
        routing_headers.sort();
        let mut structural_extensions = serde_json::json!({
            "mcp_server_id": trusted.server_id,
            "routing_headers": routing_headers,
        });
        if let Some(schema) = delivery_schema {
            let extension = structural_extensions
                .as_object_mut()
                .ok_or(ContractError::Invalid)?;
            extension.insert("provider_delivery_schema".to_owned(), schema);
        }
        let raw = serde_json::json!({
            "id": format!("{}/{}", trusted.server_id, definition.name),
            "name": definition.name,
            "source_type": "MCP",
            "source_id": trusted.target_identifier,
            "contract_version": trusted.contract_version,
            "owner": trusted.owner,
            "input_schema": public_input_schema,
            "output_schema": definition.output_schema,
            "description": definition.description,
            "title": definition.title,
            "annotations": definition.annotations,
            "effect": trusted.effect.as_str(),
            "failure_semantics": trusted.failure_semantics.as_str(),
            "idempotency": {
                "mode": trusted.idempotency.mode.as_str(),
                "parameter": trusted.idempotency.parameter,
                "guarantee": trusted.idempotency.guarantee.as_str(),
                "window_ms": trusted.idempotency.window_ms,
            },
            "retry_policy": {
                "allow_proven_pre_dispatch": trusted.retry_policy.allow_proven_pre_dispatch,
                "allow_atomic_reported_failure": trusted.retry_policy.allow_atomic_reported_failure,
                "allow_read_only_unknown": trusted.retry_policy.allow_read_only_unknown,
            },
            "max_execution_time_ms": trusted.max_execution_time_ms,
            "max_output_bytes": trusted.max_output_bytes,
            "scope_key_fn_identifier": trusted.scope_key_fn_identifier,
            "structural_extensions": structural_extensions,
        });
        let encoded = serde_json::to_vec(&raw).map_err(|_| ContractError::Invalid)?;
        Self::from_json(&encoded)
    }

    pub const fn id(&self) -> &ToolId {
        &self.id
    }

    pub const fn source_type(&self) -> SourceType {
        self.source_type
    }

    pub const fn effect(&self) -> ContractEffect {
        self.effect
    }

    pub const fn failure_semantics(&self) -> ContractFailureSemantics {
        self.failure_semantics
    }

    pub fn scope_key_fn_identifier(&self) -> &str {
        &self.scope_key_fn_identifier
    }

    pub fn metadata(&self) -> Option<&Value> {
        self.metadata.as_ref()
    }

    /// Parse and validate a complete contract. Errors never contain input data.
    pub fn from_json(input: &[u8]) -> Result<Self, ContractError> {
        let value = parse_bounded_json(input, MAX_SCHEMA_BYTES, MAX_JSON_DEPTH)
            .map_err(|_| ContractError::Invalid)?;
        let raw: RawToolContract =
            serde_json::from_value(value).map_err(|_| ContractError::Invalid)?;
        if !nonempty(&raw.id)
            || !nonempty(&raw.name)
            || !nonempty(&raw.source_id)
            || !nonempty(&raw.contract_version)
            || !nonempty(&raw.owner)
            || !schema_root(&raw.input_schema)
            || !raw.output_schema.as_ref().is_none_or(schema_root)
            || !raw.idempotency.valid()
            || !raw.max_execution_time_ms.is_none_or(positive_safe_integer)
            || !raw.max_output_bytes.is_none_or(positive_safe_integer)
            || !raw
                .structural_extensions
                .as_ref()
                .is_none_or(Value::is_object)
            || !raw
                .scope_key_fn_identifier
                .as_ref()
                .is_none_or(|value| nonempty(value))
        {
            return Err(ContractError::Invalid);
        }
        Ok(Self {
            id: ToolId(raw.id),
            name: raw.name,
            source_type: raw.source_type,
            source_id: raw.source_id,
            contract_version: raw.contract_version,
            owner: raw.owner,
            input_schema: raw.input_schema,
            output_schema: raw.output_schema,
            description: raw.description,
            title: raw.title,
            annotations: raw.annotations,
            structural_extensions: raw
                .structural_extensions
                .unwrap_or_else(|| Value::Object(serde_json::Map::new())),
            metadata: raw.metadata,
            effect: raw.effect,
            failure_semantics: raw.failure_semantics,
            idempotency: raw.idempotency,
            retry_policy: raw.retry_policy,
            max_execution_time_ms: raw.max_execution_time_ms,
            max_output_bytes: raw.max_output_bytes,
            scope_key_fn_identifier: raw
                .scope_key_fn_identifier
                .unwrap_or_else(|| DEFAULT_SCOPE_IDENTIFIER.to_owned()),
        })
    }
}

fn nonempty(value: &str) -> bool {
    !value.trim().is_empty()
}

fn positive_safe_integer(value: u64) -> bool {
    value > 0 && value <= MAX_SAFE_INTEGER
}

fn schema_root(value: &Value) -> bool {
    value.is_boolean() || value.is_object()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &[u8] = br#"{"id":"tool","name":"Tool","source_type":"PYTHON_CALLABLE","source_id":"fn","contract_version":"1","owner":"host","input_schema":true}"#;

    #[test]
    fn minimal_contract_uses_conservative_defaults() {
        let contract = ToolContract::from_json(MINIMAL).unwrap();
        assert_eq!(contract.effect, ContractEffect::Unknown);
        assert_eq!(
            contract.failure_semantics,
            ContractFailureSemantics::Unknown
        );
        assert_eq!(contract.scope_key_fn_identifier, DEFAULT_SCOPE_IDENTIFIER);
        assert_eq!(contract.structural_extensions, serde_json::json!({}));
    }

    #[test]
    fn rejects_missing_fields_and_bad_json() {
        for input in [
            br#"{"id":"tool"}"#.as_slice(),
            br#"{"id":"tool","id":"other"}"#.as_slice(),
            br#"{"id":"tool","name":"Tool","source_type":"PYTHON_CALLABLE","source_id":"fn","contract_version":"1","owner":"host","input_schema":{"a":1,"a":2}}"#.as_slice(),
            br#"{"id":"tool","name":"Tool","source_type":"PYTHON_CALLABLE","source_id":"fn","contract_version":"1","owner":"host","input_schema":9007199254740992}"#.as_slice(),
        ] {
            assert_eq!(ToolContract::from_json(input).unwrap_err(), ContractError::Invalid);
        }
    }

    #[test]
    fn debug_output_does_not_expose_contract_secrets() {
        let input = br#"{"id":"tool","name":"Tool","source_type":"PYTHON_CALLABLE","source_id":"fn","contract_version":"1","owner":"host","input_schema":{"secret":"CANARY_SCHEMA_47"},"metadata":{"secret":"CANARY_META_84"}}"#;
        let contract = ToolContract::from_json(input).unwrap();
        let output = format!("{contract:?}");
        assert!(!output.contains("CANARY_SCHEMA_47"));
        assert!(!output.contains("CANARY_META_84"));
    }

    #[test]
    fn mcp_discovery_has_stable_id_and_target_bound_local_hash() {
        use crate::fingerprint::compute_contract_hashes;

        let definition = || McpToolDefinition {
            name: "charge".to_owned(),
            input_schema: serde_json::json!({"type":"object","properties":{
                "region":{"type":"string","x-mcp-header":"Region"}
            }}),
            output_schema: None,
            description: Some("Charge an account".to_owned()),
            title: None,
            annotations: Some(serde_json::json!({"readOnlyHint":true})),
        };
        let mut config = TrustedMcpContractConfig {
            server_id: "billing".to_owned(),
            target_identifier: "billing-prod-v1".to_owned(),
            owner: "host".to_owned(),
            contract_version: "1".to_owned(),
            effect: ContractEffect::Unknown,
            failure_semantics: ContractFailureSemantics::Unknown,
            idempotency: Idempotency::default(),
            retry_policy: RetryPolicy::default(),
            max_execution_time_ms: None,
            max_output_bytes: None,
            scope_key_fn_identifier: DEFAULT_SCOPE_IDENTIFIER.to_owned(),
            allowed_headers: HashSet::from([("/region".to_owned(), "Mcp-Param-Region".to_owned())]),
        };
        let first = ToolContract::from_mcp_discovery(definition(), &config).unwrap();
        let round_trip = ToolContract::from_json(&first.to_json().unwrap()).unwrap();
        assert_eq!(
            compute_contract_hashes(&first).unwrap(),
            compute_contract_hashes(&round_trip).unwrap()
        );
        assert_eq!(first.id.0, "billing/charge");
        assert_eq!(first.effect, ContractEffect::Unknown);
        let hashes = compute_contract_hashes(&first).unwrap();
        assert_eq!(
            hashes.server_structural_hash.to_hex(),
            "86407f4ce630a579f570b93e356fe6bdf934d86840d0ef7308b66440c2374791"
        );
        assert_eq!(
            hashes,
            compute_contract_hashes(
                &ToolContract::from_mcp_discovery(definition(), &config).unwrap()
            )
            .unwrap()
        );
        config.target_identifier = "billing-prod-v2".to_owned();
        let changed = compute_contract_hashes(
            &ToolContract::from_mcp_discovery(definition(), &config).unwrap(),
        )
        .unwrap();
        assert_eq!(
            hashes.server_structural_hash,
            changed.server_structural_hash
        );
        assert_ne!(hashes.local_contract_hash, changed.local_contract_hash);
        config.allowed_headers.clear();
        assert!(ToolContract::from_mcp_discovery(definition(), &config).is_err());
    }
}
