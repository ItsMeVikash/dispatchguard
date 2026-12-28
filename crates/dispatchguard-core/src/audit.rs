use std::time::SystemTime;

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use hmac::{Hmac, Mac};
use serde_json::json;
use sha2::Sha256;
use thiserror::Error;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::fingerprint::ContractHashes;
use crate::state::{ExecutionState, InvocationId, RetryDecision, TenantId, ToolId};

/// Metadata-only event. No raw arguments, results, credentials, or scope keys.
#[derive(Debug, Clone)]
pub struct AuditEvent {
    pub event_id: Uuid,
    pub invocation_id: InvocationId,
    pub tool_id: ToolId,
    pub tenant_id: TenantId,
    pub principal_id: String,
    pub agent_id: String,
    pub state: ExecutionState,
    pub retry_decision: Option<RetryDecision>,
    pub reason_code: Option<&'static str>,
    pub output_withheld: bool,
    pub withheld_reason: Option<&'static str>,
    pub unknown: bool,
    pub arguments_hmac: Vec<u8>,
    pub hmac_key_id: String,
    pub timestamp: SystemTime,
    pub contract_hashes: Option<ContractHashes>,
    pub policy_version: Option<String>,
    pub evidence: Option<&'static str>,
    pub duration_ms: Option<u64>,
    pub protocol_version: Option<String>,
}

/// An encrypted v1 event stored by the journal. The plaintext never enters a row.
pub struct EncryptedAuditEvent {
    pub event_id: Uuid,
    pub tenant_id: TenantId,
    pub key_id: String,
    pub nonce: [u8; 24],
    pub ciphertext: Vec<u8>,
}

pub struct AuditDelivery {
    pub event_id: Uuid,
    pub tenant_id: TenantId,
    pub redacted_jcs: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditHealth {
    pub pending_events: u64,
    pub pending_encrypted_bytes: u64,
    pub capacity_bytes: u64,
    pub delivery_degraded: bool,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AuditCryptoError {
    #[error("audit encryption unavailable")]
    Unavailable,
    #[error("audit event authentication failed")]
    Authentication,
}

/// Purpose-separated encryption key derived only inside the Rust core.
pub struct AuditCipher {
    key: Zeroizing<[u8; 32]>,
}

impl AuditCipher {
    pub fn from_root_key(root_key: &[u8]) -> Result<Self, AuditCryptoError> {
        if root_key.len() < 32 {
            return Err(AuditCryptoError::Unavailable);
        }
        let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(root_key)
            .map_err(|_| AuditCryptoError::Unavailable)?;
        mac.update(b"dispatchguard:audit-encryption-key:v1");
        let digest = mac.finalize().into_bytes();
        let mut key = Zeroizing::new([0_u8; 32]);
        key.copy_from_slice(&digest);
        Ok(Self { key })
    }

    pub fn encrypt(&self, event: &AuditEvent) -> Result<EncryptedAuditEvent, AuditCryptoError> {
        let plaintext = event.redacted_jcs()?;
        let aad = associated_data(&event.tenant_id, event.event_id, &event.hmac_key_id)?;
        let mut nonce = [0_u8; 24];
        getrandom::fill(&mut nonce).map_err(|_| AuditCryptoError::Unavailable)?;
        let cipher = XChaCha20Poly1305::new_from_slice(self.key.as_ref())
            .map_err(|_| AuditCryptoError::Unavailable)?;
        let xnonce =
            XNonce::try_from(nonce.as_slice()).map_err(|_| AuditCryptoError::Unavailable)?;
        let ciphertext = cipher
            .encrypt(
                &xnonce,
                Payload {
                    msg: &plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| AuditCryptoError::Unavailable)?;
        Ok(EncryptedAuditEvent {
            event_id: event.event_id,
            tenant_id: event.tenant_id.clone(),
            key_id: event.hmac_key_id.clone(),
            nonce,
            ciphertext,
        })
    }

    pub fn decrypt(&self, event: &EncryptedAuditEvent) -> Result<Vec<u8>, AuditCryptoError> {
        let aad = associated_data(&event.tenant_id, event.event_id, &event.key_id)?;
        let cipher = XChaCha20Poly1305::new_from_slice(self.key.as_ref())
            .map_err(|_| AuditCryptoError::Unavailable)?;
        let xnonce =
            XNonce::try_from(event.nonce.as_slice()).map_err(|_| AuditCryptoError::Unavailable)?;
        cipher
            .decrypt(
                &xnonce,
                Payload {
                    msg: &event.ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| AuditCryptoError::Authentication)
    }
}

fn associated_data(
    tenant_id: &TenantId,
    event_id: Uuid,
    key_id: &str,
) -> Result<Vec<u8>, AuditCryptoError> {
    serde_json_canonicalizer::to_vec(&json!({
        "version": 1,
        "tenant_id": tenant_id.0,
        "event_id": event_id.to_string(),
        "key_id": key_id,
    }))
    .map_err(|_| AuditCryptoError::Unavailable)
}

impl AuditEvent {
    pub fn redacted_jcs(&self) -> Result<Vec<u8>, AuditCryptoError> {
        let timestamp = self
            .timestamp
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|_| AuditCryptoError::Unavailable)?
            .as_millis();
        let arguments_hmac = self
            .arguments_hmac
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        serde_json_canonicalizer::to_vec(&json!({
            "format_version": 1,
            "event_id": self.event_id.to_string(),
            "invocation_id": self.invocation_id.0,
            "tool_id": self.tool_id.0,
            "tenant_id": self.tenant_id.0,
            "principal_id": self.principal_id,
            "agent_id": self.agent_id,
            "execution_state": self.state.as_db_str(),
            "retry_decision": self.retry_decision.map(|value| value.as_db_str()),
            "error_category": self.reason_code,
            "output_withheld": self.output_withheld,
            "withheld_reason": self.withheld_reason,
            "unknown": self.unknown,
            "arguments_hmac": arguments_hmac,
            "hmac_key_id": self.hmac_key_id,
            "timestamp_ms": timestamp,
            "redaction_profile": "v1",
            "server_structural_hash": self.contract_hashes.as_ref().map(|hashes| hashes.server_structural_hash.to_hex()),
            "server_semantic_hash": self.contract_hashes.as_ref().map(|hashes| hashes.server_semantic_hash.to_hex()),
            "local_contract_hash": self.contract_hashes.as_ref().map(|hashes| hashes.local_contract_hash.to_hex()),
            "policy_version": self.policy_version,
            "evidence": self.evidence,
            "duration_ms": self.duration_ms,
            "protocol_version": self.protocol_version,
        }))
        .map_err(|_| AuditCryptoError::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use uuid::Uuid;

    use super::{AuditCipher, AuditCryptoError, AuditEvent, associated_data};
    use crate::state::{ExecutionState, InvocationId, TenantId, ToolId};

    fn event() -> AuditEvent {
        AuditEvent {
            event_id: Uuid::new_v4(),
            invocation_id: InvocationId("invocation-1".into()),
            tool_id: ToolId("tool-1".into()),
            tenant_id: TenantId("tenant-1".into()),
            principal_id: "principal-1".into(),
            agent_id: "agent-1".into(),
            state: ExecutionState::Dispatching,
            retry_decision: None,
            reason_code: None,
            output_withheld: false,
            withheld_reason: None,
            unknown: false,
            arguments_hmac: vec![0xa5; 32],
            hmac_key_id: "root-1".into(),
            timestamp: SystemTime::now(),
            contract_hashes: None,
            policy_version: None,
            evidence: None,
            duration_ms: None,
            protocol_version: None,
        }
    }

    #[test]
    fn encrypted_event_is_redacted_and_uses_a_fresh_nonce() {
        let cipher = AuditCipher::from_root_key(&[7_u8; 32]).unwrap();
        let event = event();
        let first = cipher.encrypt(&event).unwrap();
        let second = cipher.encrypt(&event).unwrap();
        assert_ne!(first.nonce, second.nonce);
        assert_ne!(first.ciphertext, second.ciphertext);
        let plaintext = cipher.decrypt(&first).unwrap();
        assert_eq!(plaintext, event.redacted_jcs().unwrap());
        assert!(!plaintext.windows(13).any(|v| v == b"secret-canary"));
        assert!(!first.ciphertext.windows(11).any(|v| v == b"principal-1"));
    }

    #[test]
    fn audit_key_and_associated_data_match_adr_0018_v1() {
        let cipher = AuditCipher::from_root_key(&[7_u8; 32]).unwrap();
        let derived = cipher
            .key
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(
            derived,
            "00aafce27d6a8d415b0ebd91aa6d13a23a84a183ed51eac71f961801a9b9e9cf"
        );
        let event_id = Uuid::parse_str("00000000-0000-0000-0000-000000000001").unwrap();
        let aad = associated_data(&TenantId("tenant-1".into()), event_id, "root-1").unwrap();
        assert_eq!(
            aad,
            br#"{"event_id":"00000000-0000-0000-0000-000000000001","key_id":"root-1","tenant_id":"tenant-1","version":1}"#
        );
    }

    #[test]
    fn tamper_or_cross_tenant_swap_fails_authentication() {
        let cipher = AuditCipher::from_root_key(&[7_u8; 32]).unwrap();
        let mut encrypted = cipher.encrypt(&event()).unwrap();
        encrypted.tenant_id = TenantId("other-tenant".into());
        assert_eq!(
            cipher.decrypt(&encrypted).unwrap_err(),
            AuditCryptoError::Authentication
        );
        encrypted.tenant_id = TenantId("tenant-1".into());
        if let Some(byte) = encrypted.ciphertext.first_mut() {
            *byte ^= 1;
        }
        assert_eq!(
            cipher.decrypt(&encrypted).unwrap_err(),
            AuditCryptoError::Authentication
        );
    }

    #[test]
    fn distinct_root_key_cannot_decrypt_event() {
        let first = AuditCipher::from_root_key(&[7_u8; 32]).unwrap();
        let second = AuditCipher::from_root_key(&[8_u8; 32]).unwrap();
        let encrypted = first.encrypt(&event()).unwrap();
        assert_eq!(
            second.decrypt(&encrypted).unwrap_err(),
            AuditCryptoError::Authentication
        );
    }

    #[test]
    fn representative_encrypted_event_fits_documented_spool_budget() {
        let mut sample = event();
        sample.tool_id = ToolId("billing/invoice-create".into());
        sample.principal_id = "service-principal-example".into();
        sample.agent_id = "invoice-agent-example".into();
        sample.policy_version = Some("billing-policy:2026-12".into());
        sample.protocol_version = Some("2026-07-28".into());
        sample.contract_hashes = Some(
            crate::fingerprint::compute_contract_hashes(
                &crate::contract::ToolContract::from_json(
                    br#"{"id":"billing/invoice-create","name":"invoice-create","source_type":"MCP","source_id":"billing","contract_version":"1","owner":"host","input_schema":{"type":"object"}}"#,
                )
                .unwrap(),
            )
            .unwrap(),
        );
        let plaintext = sample.redacted_jcs().unwrap();
        let stored = AuditCipher::from_root_key(&[7_u8; 32])
            .unwrap()
            .encrypt(&sample)
            .unwrap();
        assert_eq!(stored.ciphertext.len(), plaintext.len() + 16);
        assert!(stored.ciphertext.len() < 2_048);
        eprintln!(
            "representative audit event: plaintext={} encrypted={} bytes",
            plaintext.len(),
            stored.ciphertext.len()
        );
    }
}
