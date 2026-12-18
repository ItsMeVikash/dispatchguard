use dispatchguard_core::canonical::{CanonicalizationError, canonicalize_strict_json};
use serde_json::Value;

#[test]
fn shared_canonical_vectors() {
    let vectors: Value = serde_json::from_str(include_str!("vectors/canonical_json.json")).unwrap();
    for vector in vectors["accepted"].as_array().unwrap() {
        let input = vector["input"].as_str().unwrap();
        let expected = vector["canonical"].as_str().unwrap();
        let actual = canonicalize_strict_json(input.as_bytes()).unwrap();
        assert_eq!(actual, expected.as_bytes(), "{}", vector["name"]);
    }
    for vector in vectors["rejected"].as_array().unwrap() {
        let input = vector["input"].as_str().unwrap();
        assert_eq!(
            canonicalize_strict_json(input.as_bytes()),
            Err(CanonicalizationError::InvalidInput),
            "{}",
            vector["name"]
        );
    }
}
