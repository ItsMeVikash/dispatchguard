use std::collections::{HashMap, HashSet};
use std::fmt::Debug;
use std::sync::Arc;

use serde_json::Value;

use crate::contract::{SourceType, ToolContract};
use crate::fingerprint::{ContractHashes, compute_contract_hashes};
use crate::schema::CompiledSchema;
use crate::state::{TenantId, ToolId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvocationContext {
    pub principal_id: String,
    pub agent_id: String,
    pub tenant_id: TenantId,
    pub metadata: Value,
    pub intent_id: Option<String>,
    pub session_id: Option<String>,
    pub correlation_id: Option<String>,
}

pub const BUILTIN_POLICY_VERSION: &str = "allowlist-v1";

pub trait PolicyEvaluator: Debug + Send + Sync {
    fn evaluate(
        &self,
        context: &InvocationContext,
        contract: &ToolContract,
        arguments: &Value,
    ) -> PolicyDecision;
}

#[derive(Debug, Clone)]
pub struct ToolRegistration {
    pub contract: ToolContract,
    pub allowed_principals: HashSet<String>,
    pub policy_version: String,
    pub policy_evaluator: Option<Arc<dyn PolicyEvaluator>>,
    pub allowed_approvers: HashMap<TenantId, HashSet<String>>,
}

impl ToolRegistration {
    pub fn allowlist_only(contract: ToolContract, allowed_principals: HashSet<String>) -> Self {
        Self {
            contract,
            allowed_principals,
            policy_version: BUILTIN_POLICY_VERSION.to_owned(),
            policy_evaluator: None,
            allowed_approvers: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RegisteredTool {
    pub contract: ToolContract,
    pub hashes: ContractHashes,
    pub allowed_principals: HashSet<String>,
    pub input_validator: Arc<CompiledSchema>,
    pub policy_version: String,
    pub policy_evaluator: Option<Arc<dyn PolicyEvaluator>>,
    pub allowed_approvers: HashMap<TenantId, HashSet<String>>,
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
        self.register_with_mcp_headers(tool, None)
    }

    /// Register a discovered MCP contract with only the host-approved header paths.
    pub fn register_mcp(
        &mut self,
        tool: ToolRegistration,
        allowed_headers: &HashSet<(String, String)>,
    ) -> Result<ContractHashes, RegistrationError> {
        if tool.contract.source_type() != SourceType::Mcp {
            return Err(RegistrationError::InvalidRegistration);
        }
        let mut routing: Vec<_> = allowed_headers.iter().collect();
        routing.sort();
        let expected_routing =
            serde_json::to_value(routing).map_err(|_| RegistrationError::InvalidRegistration)?;
        let server_id = tool
            .contract
            .id()
            .0
            .split_once('/')
            .map(|(server, _)| server);
        if server_id.is_none_or(str::is_empty)
            || tool
                .contract
                .structural_extensions
                .get("mcp_server_id")
                .and_then(serde_json::Value::as_str)
                != server_id
            || tool.contract.structural_extensions.get("routing_headers") != Some(&expected_routing)
        {
            return Err(RegistrationError::InvalidRegistration);
        }
        self.register_with_mcp_headers(tool, Some(allowed_headers))
    }

    /// Replace only an existing MCP definition after rediscovery. Validate the
    /// complete candidate before changing the live registry entry.
    pub fn replace_mcp(
        &mut self,
        tool: ToolRegistration,
        allowed_headers: &HashSet<(String, String)>,
    ) -> Result<ContractHashes, RegistrationError> {
        let id = tool.contract.id().clone();
        if self
            .tools
            .get(&id)
            .is_none_or(|registered| registered.contract.source_type() != SourceType::Mcp)
        {
            return Err(RegistrationError::InvalidRegistration);
        }
        let mut candidate = Self::default();
        let hashes = candidate.register_mcp(tool, allowed_headers)?;
        let replacement = candidate
            .tools
            .remove(&id)
            .ok_or(RegistrationError::InvalidRegistration)?;
        self.tools.insert(id, replacement);
        Ok(hashes)
    }

    fn register_with_mcp_headers(
        &mut self,
        tool: ToolRegistration,
        allowed_headers: Option<&HashSet<(String, String)>>,
    ) -> Result<ContractHashes, RegistrationError> {
        if tool.allowed_principals.is_empty()
            || tool
                .allowed_principals
                .iter()
                .any(|principal| principal.trim().is_empty())
        {
            return Err(RegistrationError::InvalidRegistration);
        }
        if tool.policy_version.trim().is_empty()
            || (tool.policy_evaluator.is_none() && tool.policy_version != BUILTIN_POLICY_VERSION)
            || tool.allowed_approvers.iter().any(|(tenant, approvers)| {
                tenant.0.trim().is_empty()
                    || approvers.is_empty()
                    || approvers.iter().any(|approver| approver.trim().is_empty())
            })
        {
            return Err(RegistrationError::InvalidRegistration);
        }
        if self.tools.contains_key(tool.contract.id()) {
            return Err(RegistrationError::DuplicateTool);
        }
        let input_validator = Arc::new(
            match allowed_headers {
                Some(allowed) => CompiledSchema::compile_mcp(&tool.contract.input_schema, allowed),
                None => CompiledSchema::compile(&tool.contract.input_schema),
            }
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
                policy_version: tool.policy_version,
                policy_evaluator: tool.policy_evaluator,
                allowed_approvers: tool.allowed_approvers,
            },
        );
        Ok(hashes)
    }

    pub fn get(&self, tool_id: &ToolId) -> Option<&RegisteredTool> {
        self.tools.get(tool_id)
    }

    #[cfg(test)]
    pub(crate) fn get_mut(&mut self, tool_id: &ToolId) -> Option<&mut RegisteredTool> {
        self.tools.get_mut(tool_id)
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
    RequireApproval,
}

/// A missing or unusable trusted policy always denies dispatch.
pub fn evaluate_policy(
    tool: Option<&RegisteredTool>,
    context: &InvocationContext,
    arguments: &Value,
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
    if !tool.allowed_principals.contains(&context.principal_id) {
        return PolicyDecision::Deny;
    }
    match &tool.policy_evaluator {
        Some(evaluator) => evaluator.evaluate(context, &tool.contract, arguments),
        None => PolicyDecision::Allow,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use proptest::prelude::*;

    use super::*;

    fn context(principal: &str) -> InvocationContext {
        InvocationContext {
            principal_id: principal.to_owned(),
            agent_id: "agent".to_owned(),
            tenant_id: TenantId("tenant".to_owned()),
            metadata: serde_json::Value::Null,
            intent_id: None,
            session_id: None,
            correlation_id: None,
        }
    }

    #[test]
    fn missing_or_wrong_policy_denies() {
        let mut registry = ToolRegistry::default();
        let tool = ToolRegistration {
            contract: ToolContract::from_json(br#"{"id":"tool","name":"Tool","source_type":"PYTHON_CALLABLE","source_id":"tool","contract_version":"1","owner":"host","input_schema":true}"#).unwrap(),
            allowed_principals: HashSet::from(["alice".to_owned()]),
            policy_version: crate::policy::BUILTIN_POLICY_VERSION.to_owned(),
            policy_evaluator: None,
            allowed_approvers: Default::default(),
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
            evaluate_policy(None, &context("alice"), &Value::Null),
            PolicyDecision::Deny
        );
        assert_eq!(
            evaluate_policy(
                registry.get(&ToolId("tool".to_owned())),
                &context("bob"),
                &Value::Null
            ),
            PolicyDecision::Deny
        );
        assert_eq!(
            evaluate_policy(
                registry.get(&ToolId("tool".to_owned())),
                &context("alice"),
                &Value::Null
            ),
            PolicyDecision::Allow
        );
    }

    #[test]
    fn registration_rejects_untrusted_policy_configuration() {
        let contract = ToolContract::from_json(br#"{"id":"tool","name":"Tool","source_type":"PYTHON_CALLABLE","source_id":"tool","contract_version":"1","owner":"host","input_schema":true}"#).unwrap();
        let mut registration =
            ToolRegistration::allowlist_only(contract, HashSet::from(["alice".to_owned()]));
        registration.policy_version.clear();
        assert_eq!(
            ToolRegistry::default().register(registration.clone()),
            Err(RegistrationError::InvalidRegistration)
        );
        registration.policy_version = BUILTIN_POLICY_VERSION.to_owned();
        registration
            .allowed_approvers
            .insert(TenantId("tenant".to_owned()), HashSet::new());
        assert_eq!(
            ToolRegistry::default().register(registration.clone()),
            Err(RegistrationError::InvalidRegistration)
        );
        registration.allowed_approvers.clear();
        registration.allowed_principals = HashSet::from([" ".to_owned()]);
        assert_eq!(
            ToolRegistry::default().register(registration),
            Err(RegistrationError::InvalidRegistration)
        );
    }

    #[test]
    fn mcp_header_registration_requires_exact_trusted_allowlist() {
        let contract = ToolContract::from_json(br#"{"id":"server/tool","name":"Tool","source_type":"MCP","source_id":"target","contract_version":"1","owner":"host","input_schema":{"type":"object","properties":{"region":{"type":"string","x-mcp-header":"Region"}}},"structural_extensions":{"mcp_server_id":"server","routing_headers":[["/region","Mcp-Param-Region"]]}}"#).unwrap();
        let registration =
            ToolRegistration::allowlist_only(contract, HashSet::from(["alice".to_owned()]));
        assert_eq!(
            ToolRegistry::default().register(registration.clone()),
            Err(RegistrationError::InvalidRegistration)
        );
        assert_eq!(
            ToolRegistry::default().register_mcp(registration.clone(), &HashSet::new()),
            Err(RegistrationError::InvalidRegistration)
        );
        let allowed = HashSet::from([("/region".to_owned(), "Mcp-Param-Region".to_owned())]);
        assert!(
            ToolRegistry::default()
                .register_mcp(registration, &allowed)
                .is_ok()
        );
    }

    #[derive(Debug)]
    struct AlwaysAllow;

    impl PolicyEvaluator for AlwaysAllow {
        fn evaluate(&self, _: &InvocationContext, _: &ToolContract, _: &Value) -> PolicyDecision {
            PolicyDecision::Allow
        }
    }

    proptest! {
        #[test]
        fn arbitrary_non_allowlisted_principal_cannot_be_widened(
            principal in ".{1,64}"
        ) {
            let mut registry = ToolRegistry::default();
            registry.register(ToolRegistration {
                contract: ToolContract::from_json(br#"{"id":"tool","name":"Tool","source_type":"PYTHON_CALLABLE","source_id":"tool","contract_version":"1","owner":"host","input_schema":true}"#).unwrap(),
                allowed_principals: HashSet::from(["alice".to_owned()]),
                policy_version: "v1".to_owned(),
                policy_evaluator: Some(Arc::new(AlwaysAllow)),
                allowed_approvers: Default::default(),
            }).unwrap();
            let decision = evaluate_policy(
                registry.get(&ToolId("tool".to_owned())),
                &context(&principal),
                &Value::Null,
            );
            if principal == "alice" {
                prop_assert_eq!(decision, PolicyDecision::Allow);
            } else {
                prop_assert_eq!(decision, PolicyDecision::Deny);
            }
        }
    }
}
