//! Host-bound provider idempotency key derivation (PRD §9).

use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::policy::InvocationContext;
use crate::state::ToolId;

const KEY_DOMAIN: &[u8] = b"dispatchguard:idempotency-key:v1\0";
const ARGUMENT_DOMAIN: &[u8] = b"dispatchguard:idempotency-arguments:v1\0";

#[derive(Debug, Error, PartialEq, Eq)]
#[error("invalid idempotency context")]
pub struct IdempotencyError;

pub struct IdempotencyBinding {
    key: Zeroizing<[u8; 32]>,
    arguments_hmac: [u8; 32],
}

impl IdempotencyBinding {
    pub fn derive(
        root_key: &[u8],
        runtime_id: Uuid,
        context: &InvocationContext,
        tool_id: &ToolId,
        validated_arguments: &Value,
    ) -> Result<Self, IdempotencyError> {
        if root_key.len() < 32
            || context.tenant_id.0.trim().is_empty()
            || context.principal_id.trim().is_empty()
            || tool_id.0.trim().is_empty()
            || !valid_identifier(context.intent_id.as_deref())
            || !valid_identifier(context.session_id.as_deref())
        {
            return Err(IdempotencyError);
        }
        let canonical_arguments =
            serde_json_canonicalizer::to_vec(validated_arguments).map_err(|_| IdempotencyError)?;
        let intent = if let Some(intent) = &context.intent_id {
            intent.clone()
        } else {
            let session = context
                .session_id
                .clone()
                .unwrap_or_else(|| runtime_id.to_string());
            let fallback = serde_json_canonicalizer::to_vec(&serde_json::json!({
                "session_id": session,
                "tool_id": tool_id.0,
                "arguments": validated_arguments,
            }))
            .map_err(|_| IdempotencyError)?;
            let digest = Sha256::digest(fallback);
            format!("fallback:{}", hex(&digest))
        };
        let input = serde_json_canonicalizer::to_vec(&serde_json::json!({
            "tenant_id": context.tenant_id.0,
            "principal_id": context.principal_id,
            "tool_id": tool_id.0,
            "intent_id": intent,
        }))
        .map_err(|_| IdempotencyError)?;
        let key = keyed_digest(root_key, KEY_DOMAIN, &input)?;
        let arguments_hmac = keyed_digest(root_key, ARGUMENT_DOMAIN, &canonical_arguments)?;
        Ok(Self {
            key: Zeroizing::new(key),
            arguments_hmac,
        })
    }

    pub fn key_bytes(&self) -> &[u8; 32] {
        &self.key
    }

    pub fn key_hex(&self) -> String {
        hex(self.key.as_ref())
    }

    pub fn arguments_hmac(&self) -> &[u8; 32] {
        &self.arguments_hmac
    }

    pub fn journal_tag(&self) -> [u8; 32] {
        let digest = Sha256::digest(self.key.as_ref());
        let mut output = [0_u8; 32];
        output.copy_from_slice(&digest);
        output
    }
}

fn valid_identifier(value: Option<&str>) -> bool {
    value.is_none_or(|value| !value.trim().is_empty() && value.len() <= 256)
}

fn keyed_digest(root_key: &[u8], domain: &[u8], data: &[u8]) -> Result<[u8; 32], IdempotencyError> {
    let mut mac =
        <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(root_key).map_err(|_| IdempotencyError)?;
    mac.update(domain);
    mac.update(data);
    let result = mac.finalize().into_bytes();
    let mut output = [0_u8; 32];
    output.copy_from_slice(&result);
    Ok(output)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::TenantId;

    fn context() -> InvocationContext {
        InvocationContext {
            principal_id: "principal".into(),
            agent_id: "agent".into(),
            tenant_id: TenantId("tenant".into()),
            metadata: Value::Null,
            intent_id: Some("intent".into()),
            session_id: None,
            correlation_id: None,
        }
    }

    #[test]
    fn canonical_arguments_bind_one_key_and_detect_conflicts() {
        let root = [7_u8; 32];
        let runtime = Uuid::new_v4();
        let tool = ToolId("tool".into());
        let left = IdempotencyBinding::derive(
            &root,
            runtime,
            &context(),
            &tool,
            &serde_json::json!({"a":1,"b":2}),
        )
        .unwrap();
        let reordered = IdempotencyBinding::derive(
            &root,
            runtime,
            &context(),
            &tool,
            &serde_json::json!({"b":2,"a":1}),
        )
        .unwrap();
        let changed = IdempotencyBinding::derive(
            &root,
            runtime,
            &context(),
            &tool,
            &serde_json::json!({"a":3,"b":2}),
        )
        .unwrap();
        assert_eq!(left.key_bytes(), reordered.key_bytes());
        assert_eq!(left.arguments_hmac(), reordered.arguments_hmac());
        assert_eq!(left.key_bytes(), changed.key_bytes());
        assert_ne!(left.arguments_hmac(), changed.arguments_hmac());
        let mut correlated = context();
        correlated.correlation_id = Some("private-correlation-canary".into());
        let with_correlation = IdempotencyBinding::derive(
            &root,
            runtime,
            &correlated,
            &tool,
            &serde_json::json!({"b":2,"a":1}),
        )
        .unwrap();
        assert_eq!(left.key_bytes(), with_correlation.key_bytes());
        assert_eq!(left.arguments_hmac(), with_correlation.arguments_hmac());
    }

    #[test]
    fn tenant_principal_and_runtime_fallback_separate_keys() {
        let root = [7_u8; 32];
        let runtime = Uuid::new_v4();
        let tool = ToolId("tool".into());
        let args = serde_json::json!({"a":1});
        let first = IdempotencyBinding::derive(&root, runtime, &context(), &tool, &args).unwrap();
        let mut other = context();
        other.tenant_id = TenantId("other".into());
        let cross_tenant =
            IdempotencyBinding::derive(&root, runtime, &other, &tool, &args).unwrap();
        assert_ne!(first.key_bytes(), cross_tenant.key_bytes());
        other = context();
        other.principal_id = "other".into();
        let cross_principal =
            IdempotencyBinding::derive(&root, runtime, &other, &tool, &args).unwrap();
        assert_ne!(first.key_bytes(), cross_principal.key_bytes());
        other = context();
        other.intent_id = None;
        let fallback = IdempotencyBinding::derive(&root, runtime, &other, &tool, &args).unwrap();
        let restart =
            IdempotencyBinding::derive(&root, Uuid::new_v4(), &other, &tool, &args).unwrap();
        assert_ne!(fallback.key_bytes(), restart.key_bytes());
    }
}
