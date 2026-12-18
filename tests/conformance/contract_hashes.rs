use dispatchguard_core::contract::ToolContract;
use dispatchguard_core::fingerprint::compute_contract_hashes;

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
