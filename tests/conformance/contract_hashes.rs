use dispatchguard_core::contract::ToolContract;
use dispatchguard_core::fingerprint::compute_contract_hashes;
use dispatchguard_core::idempotency::IdempotencyBinding;
use dispatchguard_core::policy::InvocationContext;
use dispatchguard_core::state::{TenantId, ToolId};
use uuid::Uuid;

#[test]
fn shared_contract_hash_vectors() {
    let vectors: serde_json::Value =
        serde_json::from_str(include_str!("vectors/contract_hashes.json")).unwrap();
    for case in vectors["accepted"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let contract = ToolContract::from_json(case["input"].as_str().unwrap().as_bytes()).unwrap();
        let hashes = compute_contract_hashes(&contract).unwrap();
        assert_eq!(
            hashes.server_structural_hash.to_hex(),
            case["expected"]["server_structural_hash"].as_str().unwrap(),
            "{name}"
        );
        assert_eq!(
            hashes.server_semantic_hash.to_hex(),
            case["expected"]["server_semantic_hash"].as_str().unwrap(),
            "{name}"
        );
        assert_eq!(
            hashes.local_contract_hash.to_hex(),
            case["expected"]["local_contract_hash"].as_str().unwrap(),
            "{name}"
        );
    }
    for case in vectors["rejected"].as_array().unwrap() {
        assert!(
            ToolContract::from_json(case["input"].as_str().unwrap().as_bytes()).is_err(),
            "{}",
            case["name"].as_str().unwrap()
        );
    }
}

#[test]
fn correlation_context_cannot_change_shared_hashes_or_provider_key() {
    let vectors: serde_json::Value =
        serde_json::from_str(include_str!("vectors/contract_hashes.json")).unwrap();
    let cases = vectors["accepted"].as_array().unwrap();
    let base = ToolContract::from_json(cases[0]["input"].as_str().unwrap().as_bytes()).unwrap();
    let reordered =
        ToolContract::from_json(cases[1]["input"].as_str().unwrap().as_bytes()).unwrap();
    assert_eq!(
        compute_contract_hashes(&base).unwrap(),
        compute_contract_hashes(&reordered).unwrap()
    );
    let context = InvocationContext {
        principal_id: "alice".into(),
        agent_id: "agent".into(),
        tenant_id: TenantId("tenant".into()),
        metadata: serde_json::Value::Null,
        intent_id: Some("intent".into()),
        session_id: None,
        correlation_id: None,
    };
    let mut correlated = context.clone();
    correlated.correlation_id = Some("private-correlation".into());
    let runtime_id = Uuid::new_v4();
    let tool = ToolId("tool".into());
    let arguments = serde_json::json!({"b":2,"a":1});
    let first =
        IdempotencyBinding::derive(&[7; 32], runtime_id, &context, &tool, &arguments).unwrap();
    let second =
        IdempotencyBinding::derive(&[7; 32], runtime_id, &correlated, &tool, &arguments).unwrap();
    assert_eq!(first.key_bytes(), second.key_bytes());
    assert_eq!(first.arguments_hmac(), second.arguments_hmac());
}
