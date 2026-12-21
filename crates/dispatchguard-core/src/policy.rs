use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::contract::ToolContract;
use crate::fingerprint::{ContractHashes, compute_contract_hashes};
use crate::schema::CompiledSchema;
use crate::state::{TenantId, ToolId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvocationContext {
    pub principal_id: String,
    pub agent_id: String,
    pub tenant_id: TenantId,
}

#[derive(Debug, Clone)]
pub struct ToolRegistration {
    pub contract: ToolContract,
    pub allowed_principals: HashSet<String>,
}

#[derive(Debug, Clone)]
pub struct RegisteredTool {
    pub contract: ToolContract,
    pub hashes: ContractHashes,
    pub allowed_principals: HashSet<String>,
    pub input_validator: Arc<CompiledSchema>,
}

#[derive(Debug, Default)]
pub struct ToolRegistry {
    tools: HashMap<ToolId, RegisteredTool>,
}

impl ToolRegistry {
    pub fn register(
        &mut self,
        tool: ToolRegistration,
    ) -> Result<ContractHashes, RegistrationError> {
        if tool.allowed_principals.is_empty()
            || tool
                .allowed_principals
                .iter()
                .any(|principal| principal.trim().is_empty())
        {
            return Err(RegistrationError::InvalidRegistration);
        }
        if self.tools.contains_key(tool.contract.id()) {
            return Err(RegistrationError::DuplicateTool);
        }
        let input_validator = Arc::new(
            CompiledSchema::compile(&tool.contract.input_schema)
                .map_err(|_| RegistrationError::InvalidRegistration)?,
        );
        if let Some(output) = &tool.contract.output_schema {
            CompiledSchema::compile(output).map_err(|_| RegistrationError::InvalidRegistration)?;
        }
        let hashes = compute_contract_hashes(&tool.contract)
            .map_err(|_| RegistrationError::InvalidRegistration)?;
        self.tools.insert(
            tool.contract.id().clone(),
            RegisteredTool {
                contract: tool.contract,
                hashes,
                allowed_principals: tool.allowed_principals,
                input_validator,
            },
        );
        Ok(hashes)
    }

    pub fn get(&self, tool_id: &ToolId) -> Option<&RegisteredTool> {
        self.tools.get(tool_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RegistrationError {
    #[error("invalid tool registration")]
    InvalidRegistration,
    #[error("tool already registered")]
    DuplicateTool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyDecision {
    Allow,
    Deny,
}

/// A missing or unusable trusted policy always denies dispatch.
pub fn evaluate_policy(
    tool: Option<&RegisteredTool>,
    context: &InvocationContext,
) -> PolicyDecision {
    let Some(tool) = tool else {
        return PolicyDecision::Deny;
    };
    if context.principal_id.is_empty()
        || context.agent_id.is_empty()
        || context.tenant_id.0.is_empty()
    {
        return PolicyDecision::Deny;
    }
    if tool.allowed_principals.contains(&context.principal_id) {
        PolicyDecision::Allow
    } else {
        PolicyDecision::Deny
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn context(principal: &str) -> InvocationContext {
        InvocationContext {
            principal_id: principal.to_owned(),
            agent_id: "agent".to_owned(),
            tenant_id: TenantId("tenant".to_owned()),
        }
    }

    #[test]
    fn missing_or_wrong_policy_denies() {
        let mut registry = ToolRegistry::default();
        let tool = ToolRegistration {
            contract: ToolContract::from_json(br#"{"id":"tool","name":"Tool","source_type":"PYTHON_CALLABLE","source_id":"tool","contract_version":"1","owner":"host","input_schema":true}"#).unwrap(),
            allowed_principals: HashSet::from(["alice".to_owned()]),
        };
        let hashes = registry.register(tool.clone()).unwrap();
        assert_eq!(
            registry.get(&ToolId("tool".to_owned())).unwrap().hashes,
            hashes
        );
        assert_eq!(
            registry.register(tool),
            Err(RegistrationError::DuplicateTool)
        );
        assert_eq!(
            evaluate_policy(None, &context("alice")),
            PolicyDecision::Deny
        );
        assert_eq!(
            evaluate_policy(registry.get(&ToolId("tool".to_owned())), &context("bob")),
            PolicyDecision::Deny
        );
        assert_eq!(
            evaluate_policy(registry.get(&ToolId("tool".to_owned())), &context("alice")),
            PolicyDecision::Allow
        );
    }
}
