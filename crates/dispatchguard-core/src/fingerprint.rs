//! Versioned, domain-separated ToolContract fingerprints (ADR-0009).

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::contract::{IdempotencyGuarantee, IdempotencyMode, ToolContract};

const STRUCTURAL_DOMAIN: &[u8] = b"dispatchguard/tool-contract/server-structural\0";
const SEMANTIC_DOMAIN: &[u8] = b"dispatchguard/tool-contract/server-semantic\0";
const LOCAL_DOMAIN: &[u8] = b"dispatchguard/tool-contract/local\0";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum FingerprintError {
    #[error("contract fingerprint failed")]
    Canonicalization,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ContractDigest([u8; 32]);

impl ContractDigest {
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn to_hex(self) -> String {
        let mut output = String::with_capacity(64);
        for byte in self.0 {
            output.push_str(&format!("{byte:02x}"));
        }
        output
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContractHashes {
    pub server_structural_hash: ContractDigest,
    pub server_semantic_hash: ContractDigest,
    pub local_contract_hash: ContractDigest,
}

pub fn compute_contract_hashes(
    contract: &ToolContract,
) -> Result<ContractHashes, FingerprintError> {
    Ok(ContractHashes {
        server_structural_hash: hash(STRUCTURAL_DOMAIN, structural_object(contract))?,
        server_semantic_hash: hash(SEMANTIC_DOMAIN, semantic_object(contract))?,
        local_contract_hash: hash(LOCAL_DOMAIN, local_object(contract))?,
    })
}

fn hash(domain: &[u8], object: Value) -> Result<ContractDigest, FingerprintError> {
    let canonical = serde_json_canonicalizer::to_vec(&object)
        .map_err(|_| FingerprintError::Canonicalization)?;
    let mut hasher = Sha256::new();
    hasher.update(domain);
    hasher.update(canonical);
    Ok(ContractDigest(hasher.finalize().into()))
}

fn object(entries: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    let mut map = Map::new();
    for (key, value) in entries {
        map.insert(key.to_owned(), value);
    }
    Value::Object(map)
}

fn version() -> Value {
    Value::Number(1_u64.into())
}

fn string(value: &str) -> Value {
    Value::String(value.to_owned())
}

fn optional_string(value: Option<&str>) -> Value {
    value.map_or(Value::Null, string)
}

fn optional_json(value: Option<&Value>) -> Value {
    value.cloned().unwrap_or(Value::Null)
}

fn optional_integer(value: Option<u64>) -> Value {
    value.map_or(Value::Null, |number| Value::Number(number.into()))
}

fn structural_object(contract: &ToolContract) -> Value {
    object([
        ("algorithm_version", version()),
        ("name", string(&contract.name)),
        ("input_schema", contract.input_schema.clone()),
        (
            "output_schema",
            optional_json(contract.output_schema.as_ref()),
        ),
        (
            "structural_extensions",
            contract.structural_extensions.clone(),
        ),
    ])
}

fn semantic_object(contract: &ToolContract) -> Value {
    object([
        ("algorithm_version", version()),
        (
            "description",
            optional_string(contract.description.as_deref()),
        ),
        ("title", optional_string(contract.title.as_deref())),
        ("annotations", optional_json(contract.annotations.as_ref())),
    ])
}

fn idempotency_object(contract: &ToolContract) -> Value {
    let mut entries = vec![
        ("mode", string(contract.idempotency.mode.as_str())),
        ("guarantee", string(contract.idempotency.guarantee.as_str())),
    ];
    if contract.idempotency.mode != IdempotencyMode::None {
        entries.push((
            "parameter",
            optional_string(contract.idempotency.parameter.as_deref()),
        ));
    }
    if contract.idempotency.guarantee == IdempotencyGuarantee::ProviderEnforced {
        entries.push((
            "window_ms",
            optional_integer(contract.idempotency.window_ms),
        ));
    }
    object(entries)
}

fn retry_policy_object(contract: &ToolContract) -> Value {
    object([
        (
            "allow_proven_pre_dispatch",
            Value::Bool(contract.retry_policy.allow_proven_pre_dispatch),
        ),
        (
            "allow_atomic_reported_failure",
            Value::Bool(contract.retry_policy.allow_atomic_reported_failure),
        ),
        (
            "allow_read_only_unknown",
            Value::Bool(contract.retry_policy.allow_read_only_unknown),
        ),
    ])
}

fn local_object(contract: &ToolContract) -> Value {
    object([
        ("algorithm_version", version()),
        ("id", string(&contract.id.0)),
        ("source_type", string(contract.source_type.as_str())),
        ("source_id", string(&contract.source_id)),
        ("contract_version", string(&contract.contract_version)),
        ("effect", string(contract.effect.as_str())),
        (
            "failure_semantics",
            string(contract.failure_semantics.as_str()),
        ),
        ("idempotency", idempotency_object(contract)),
        ("retry_policy", retry_policy_object(contract)),
        (
            "max_execution_time_ms",
            optional_integer(contract.max_execution_time_ms),
        ),
        (
            "max_output_bytes",
            optional_integer(contract.max_output_bytes),
        ),
        (
            "scope_key_fn_identifier",
            string(&contract.scope_key_fn_identifier),
        ),
        ("owner", string(&contract.owner)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::ToolContract;
    use proptest::prelude::*;

    fn contract(source: &str) -> ToolContract {
        let input = format!(
            "{{\"id\":\"t\",\"name\":\"Tool\",\"source_type\":\"PYTHON_CALLABLE\",\"source_id\":\"{source}\",\"contract_version\":\"1\",\"owner\":\"host\",\"input_schema\":true}}"
        );
        ToolContract::from_json(input.as_bytes()).unwrap()
    }

    #[test]
    fn source_change_affects_only_local_hash() {
        let a = compute_contract_hashes(&contract("a")).unwrap();
        let b = compute_contract_hashes(&contract("b")).unwrap();
        assert_eq!(a.server_structural_hash, b.server_structural_hash);
        assert_eq!(a.server_semantic_hash, b.server_semantic_hash);
        assert_ne!(a.local_contract_hash, b.local_contract_hash);
    }

    #[test]
    fn domain_prefixes_differ_for_identical_payload() {
        let payload = object([("algorithm_version", version())]);
        let a = hash(STRUCTURAL_DOMAIN, payload.clone()).unwrap();
        let b = hash(SEMANTIC_DOMAIN, payload.clone()).unwrap();
        let c = hash(LOCAL_DOMAIN, payload).unwrap();
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_ne!(b, c);
    }

    #[test]
    fn schema_key_order_and_utf16_sorting_are_stable() {
        let prefix = r#"{"id":"t","name":"Tool","source_type":"PYTHON_CALLABLE","source_id":"fn","contract_version":"1","owner":"host","input_schema":{"#;
        let a = format!("{prefix}\"\":1,\"𐀀\":2}}}}");
        let b = format!("{prefix}\"𐀀\":2,\"\":1}}}}");
        let a = ToolContract::from_json(a.as_bytes()).unwrap();
        let b = ToolContract::from_json(b.as_bytes()).unwrap();
        assert_eq!(
            compute_contract_hashes(&a).unwrap(),
            compute_contract_hashes(&b).unwrap()
        );
    }

    #[test]
    fn optional_defaults_and_metadata_do_not_change_hashes() {
        let minimal = contract("fn");
        let explicit = ToolContract::from_json(br#"{"id":"t","name":"Tool","source_type":"PYTHON_CALLABLE","source_id":"fn","contract_version":"1","owner":"host","input_schema":true,"output_schema":null,"description":null,"title":null,"annotations":null,"structural_extensions":{},"metadata":{"ignored":"value"},"effect":"UNKNOWN","failure_semantics":"UNKNOWN","idempotency":{"mode":"NONE","guarantee":"NONE"},"retry_policy":{"allow_proven_pre_dispatch":false,"allow_atomic_reported_failure":false,"allow_read_only_unknown":false},"max_execution_time_ms":null,"max_output_bytes":null,"scope_key_fn_identifier":"DEFAULT_PER_PRINCIPAL"}"#).unwrap();
        assert_eq!(
            compute_contract_hashes(&minimal).unwrap(),
            compute_contract_hashes(&explicit).unwrap()
        );
    }

    proptest! {
        #[test]
        fn source_identity_is_deterministic(source in "[a-zA-Z0-9]{1,20}") {
            let value = contract(&source);
            let first = compute_contract_hashes(&value).unwrap();
            let second = compute_contract_hashes(&value).unwrap();
            prop_assert_eq!(first, second);
        }
    }
}
