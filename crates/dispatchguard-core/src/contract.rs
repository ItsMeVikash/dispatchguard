//! Trusted developer-owned tool contracts.

use serde::Deserialize;
use serde_json::Value;
use std::fmt;
use thiserror::Error;

use crate::schema::{MAX_JSON_DEPTH, MAX_SCHEMA_BYTES};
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

impl fmt::Debug for ToolContract {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ToolContract([REDACTED])")
    }
}

impl ToolContract {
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
}
