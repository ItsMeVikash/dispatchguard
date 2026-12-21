//! Versioned, domain-separated approval binding (ADR-0012).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Sha256;
use thiserror::Error;
use zeroize::Zeroizing;

use crate::strict_json::parse_bounded_json;

const TOKEN_DOMAIN: &[u8] = b"dispatchguard:approval-token:v1\0";
const TOKEN_KEY_DOMAIN: &[u8] = b"dispatchguard:approval-token-key:v1";
const ARGUMENT_KEY_DOMAIN: &[u8] = b"dispatchguard:approval-arguments-key:v1";
pub const MAX_TOKEN_BYTES: usize = 16_384;

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
#[error("invalid approval")]
pub struct ApprovalError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalClaims {
    pub invocation_id: String,
    pub tool_id: String,
    pub principal_id: String,
    pub agent_id: String,
    pub tenant_id: String,
    pub arguments_hash: String,
    pub server_structural_hash: String,
    pub server_semantic_hash: String,
    pub local_contract_hash: String,
    pub policy_version: String,
    pub approver_id: String,
    pub issued_at: u64,
    pub expires_at: u64,
    pub nonce: String,
}

impl ApprovalClaims {
    fn check(&self) -> Result<(), ApprovalError> {
        let ids = [
            &self.invocation_id,
            &self.tool_id,
            &self.principal_id,
            &self.agent_id,
            &self.tenant_id,
            &self.policy_version,
            &self.approver_id,
        ];
        if ids.iter().any(|id| id.trim().is_empty())
            || self.issued_at >= self.expires_at
            || ![
                &self.arguments_hash,
                &self.server_structural_hash,
                &self.server_semantic_hash,
                &self.local_contract_hash,
            ]
            .iter()
            .all(|hash| is_lower_hex(hash, 64))
            || !is_lower_hex(&self.nonce, 32)
        {
            return Err(ApprovalError);
        }
        Ok(())
    }
}

fn is_lower_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub struct ApprovalSigner {
    token_key: Zeroizing<Vec<u8>>,
    argument_key: Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for ApprovalSigner {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ApprovalSigner")
    }
}

impl ApprovalSigner {
    pub fn new(root_key: &[u8]) -> Result<Self, ApprovalError> {
        if root_key.len() < 32 {
            return Err(ApprovalError);
        }
        Ok(Self {
            token_key: Zeroizing::new(derive_key(root_key, TOKEN_KEY_DOMAIN)?),
            argument_key: Zeroizing::new(derive_key(root_key, ARGUMENT_KEY_DOMAIN)?),
        })
    }

    pub fn arguments_hash(&self, arguments: &Value) -> Result<String, ApprovalError> {
        let canonical = serde_json_canonicalizer::to_vec(arguments).map_err(|_| ApprovalError)?;
        Ok(lower_hex(&tag(&self.argument_key, &canonical)?))
    }

    /// Compare approval bindings through fixed-size MAC tags. The underlying
    /// HMAC verifier compares tags in constant time.
    pub fn same_binding(&self, left: &[u8], right: &[u8]) -> Result<bool, ApprovalError> {
        let expected = tag(&self.token_key, left)?;
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.token_key).map_err(|_| ApprovalError)?;
        mac.update(right);
        Ok(mac.verify_slice(&expected).is_ok())
    }

    pub fn sign(&self, claims: &ApprovalClaims) -> Result<String, ApprovalError> {
        claims.check()?;
        let value = serde_json::to_value(claims).map_err(|_| ApprovalError)?;
        let payload = serde_json_canonicalizer::to_vec(&value).map_err(|_| ApprovalError)?;
        let mut data = Vec::with_capacity(TOKEN_DOMAIN.len() + payload.len());
        data.extend_from_slice(TOKEN_DOMAIN);
        data.extend_from_slice(&payload);
        let signature = tag(&self.token_key, &data)?;
        let token = format!(
            "DGAP1.{}.{}",
            URL_SAFE_NO_PAD.encode(payload),
            URL_SAFE_NO_PAD.encode(signature)
        );
        if token.len() > MAX_TOKEN_BYTES {
            return Err(ApprovalError);
        }
        Ok(token)
    }

    pub fn verify(&self, token: &str, now: u64) -> Result<ApprovalClaims, ApprovalError> {
        if token.len() > MAX_TOKEN_BYTES {
            return Err(ApprovalError);
        }
        let mut parts = token.split('.');
        let (Some("DGAP1"), Some(payload_text), Some(tag_text), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(ApprovalError);
        };
        let payload = URL_SAFE_NO_PAD
            .decode(payload_text)
            .map_err(|_| ApprovalError)?;
        let signature = URL_SAFE_NO_PAD
            .decode(tag_text)
            .map_err(|_| ApprovalError)?;
        if URL_SAFE_NO_PAD.encode(&payload) != payload_text
            || URL_SAFE_NO_PAD.encode(&signature) != tag_text
            || signature.len() != 32
        {
            return Err(ApprovalError);
        }
        let mut data = Vec::with_capacity(TOKEN_DOMAIN.len() + payload.len());
        data.extend_from_slice(TOKEN_DOMAIN);
        data.extend_from_slice(&payload);
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.token_key).map_err(|_| ApprovalError)?;
        mac.update(&data);
        mac.verify_slice(&signature).map_err(|_| ApprovalError)?;
        let parsed =
            parse_bounded_json(&payload, MAX_TOKEN_BYTES, 64).map_err(|_| ApprovalError)?;
        let canonical = serde_json_canonicalizer::to_vec(&parsed).map_err(|_| ApprovalError)?;
        if canonical != payload {
            return Err(ApprovalError);
        }
        let claims: ApprovalClaims = serde_json::from_value(parsed).map_err(|_| ApprovalError)?;
        claims.check()?;
        if claims.issued_at > now || claims.expires_at <= now {
            return Err(ApprovalError);
        }
        Ok(claims)
    }
}

fn derive_key(root: &[u8], label: &[u8]) -> Result<Vec<u8>, ApprovalError> {
    tag(root, label)
}

fn tag(key: &[u8], data: &[u8]) -> Result<Vec<u8>, ApprovalError> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).map_err(|_| ApprovalError)?;
    mac.update(data);
    Ok(mac.finalize().into_bytes().to_vec())
}

fn lower_hex(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(result, "{byte:02x}");
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn claims() -> ApprovalClaims {
        ApprovalClaims {
            invocation_id: "inv".to_owned(),
            tool_id: "tool".to_owned(),
            principal_id: "alice".to_owned(),
            agent_id: "agent".to_owned(),
            tenant_id: "tenant".to_owned(),
            arguments_hash: "a".repeat(64),
            server_structural_hash: "b".repeat(64),
            server_semantic_hash: "c".repeat(64),
            local_contract_hash: "d".repeat(64),
            policy_version: "v1".to_owned(),
            approver_id: "ops".to_owned(),
            issued_at: 100,
            expires_at: 200,
            nonce: "e".repeat(32),
        }
    }

    #[test]
    fn canonical_argument_hash_and_token_round_trip() {
        let signer = ApprovalSigner::new(&[7; 32]).unwrap();
        assert_eq!(
            signer.arguments_hash(&json!({"a":1,"b":2})).unwrap(),
            signer.arguments_hash(&json!({"b":2,"a":1})).unwrap()
        );
        let token = signer.sign(&claims()).unwrap();
        assert_eq!(signer.verify(&token, 150).unwrap(), claims());
        assert_eq!(signer.verify(&token, 200), Err(ApprovalError));
    }

    #[test]
    fn tampered_or_noncanonical_tokens_are_rejected() {
        let signer = ApprovalSigner::new(&[7; 32]).unwrap();
        let token = signer.sign(&claims()).unwrap();
        let changed = token.replacen("DGAP1", "DGAP2", 1);
        assert_eq!(signer.verify(&changed, 150), Err(ApprovalError));
        let changed = format!("{token}.");
        assert_eq!(signer.verify(&changed, 150), Err(ApprovalError));
    }

    #[test]
    fn valid_mac_does_not_admit_missing_extra_or_noncanonical_fields() {
        fn raw_token(signer: &ApprovalSigner, payload: &[u8]) -> String {
            let mut input = TOKEN_DOMAIN.to_vec();
            input.extend_from_slice(payload);
            let signature = tag(&signer.token_key, &input).unwrap();
            format!(
                "DGAP1.{}.{}",
                URL_SAFE_NO_PAD.encode(payload),
                URL_SAFE_NO_PAD.encode(signature)
            )
        }
        let signer = ApprovalSigner::new(&[7; 32]).unwrap();
        let mut value = serde_json::to_value(claims()).unwrap();
        value.as_object_mut().unwrap().remove("agent_id");
        let missing = serde_json_canonicalizer::to_vec(&value).unwrap();
        assert_eq!(
            signer.verify(&raw_token(&signer, &missing), 150),
            Err(ApprovalError)
        );
        value
            .as_object_mut()
            .unwrap()
            .insert("agent_id".into(), json!("agent"));
        value
            .as_object_mut()
            .unwrap()
            .insert("untrusted".into(), json!(true));
        let extra = serde_json_canonicalizer::to_vec(&value).unwrap();
        assert_eq!(
            signer.verify(&raw_token(&signer, &extra), 150),
            Err(ApprovalError)
        );
        let valid =
            serde_json_canonicalizer::to_vec(&serde_json::to_value(claims()).unwrap()).unwrap();
        let mut noncanonical = b" ".to_vec();
        noncanonical.extend_from_slice(&valid);
        assert_eq!(
            signer.verify(&raw_token(&signer, &noncanonical), 150),
            Err(ApprovalError)
        );
        let duplicate = String::from_utf8(valid)
            .unwrap()
            .replacen(
                "\"tool_id\":\"tool\"",
                "\"tool_id\":\"tool\",\"tool_id\":\"tool\"",
                1,
            )
            .into_bytes();
        assert_eq!(
            signer.verify(&raw_token(&signer, &duplicate), 150),
            Err(ApprovalError)
        );
    }

    #[test]
    fn shared_python_reference_vector_matches_exact_bytes() {
        let vector: Value = serde_json::from_str(include_str!(
            "../../../tests/conformance/vectors/approval.json"
        ))
        .unwrap();
        let signer = ApprovalSigner::new(&[7; 32]).unwrap();
        assert_eq!(vector["root_key_hex"], "07".repeat(32));
        assert_eq!(
            signer.arguments_hash(&vector["arguments"]).unwrap(),
            vector["expected_arguments_hash"].as_str().unwrap()
        );
        let claims: ApprovalClaims = serde_json::from_value(vector["claims"].clone()).unwrap();
        let token = signer.sign(&claims).unwrap();
        assert_eq!(token, vector["expected_token"].as_str().unwrap());
        assert_eq!(signer.verify(&token, 150).unwrap(), claims);
    }

    proptest! {
        #[test]
        fn signed_binding_round_trips_and_modified_payload_fails(
            tool_id in "[a-zA-Z0-9_-]{1,32}"
        ) {
            let signer = ApprovalSigner::new(&[7; 32]).unwrap();
            let mut value = claims();
            value.tool_id = tool_id;
            let token = signer.sign(&value).unwrap();
            prop_assert_eq!(signer.verify(&token, 150), Ok(value));
            let tampered = token.replacen("DGAP1.", "DGAP2.", 1);
            prop_assert_eq!(signer.verify(&tampered, 150), Err(ApprovalError));
        }
    }
}
