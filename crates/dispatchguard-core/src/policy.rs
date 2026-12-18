use std::collections::{HashMap, HashSet};

use crate::state::{Effect, FailureSemantics, TenantId, ToolId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvocationContext {
    pub principal_id: String,
    pub agent_id: String,
    pub tenant_id: TenantId,
}

#[derive(Debug, Clone)]
pub struct ToolRegistration {
    pub tool_id: ToolId,
    pub effect: Effect,
    pub failure_semantics: FailureSemantics,
    pub allowed_principals: HashSet<String>,
}

#[derive(Debug, Default)]
pub struct ToolRegistry {
    tools: HashMap<ToolId, ToolRegistration>,
}

impl ToolRegistry {
    pub fn register(&mut self, tool: ToolRegistration) -> Result<(), RegistrationError> {
        if tool.tool_id.0.is_empty() || tool.allowed_principals.is_empty() {
            return Err(RegistrationError::InvalidRegistration);
        }
        if self.tools.contains_key(&tool.tool_id) {
            return Err(RegistrationError::DuplicateTool);
        }
        self.tools.insert(tool.tool_id.clone(), tool);
        Ok(())
    }

    pub fn get(&self, tool_id: &ToolId) -> Option<&ToolRegistration> {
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
    tool: Option<&ToolRegistration>,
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
            tool_id: ToolId("tool".to_owned()),
            effect: Effect::Unknown,
            failure_semantics: FailureSemantics::Unknown,
            allowed_principals: HashSet::from(["alice".to_owned()]),
        };
        registry.register(tool).unwrap();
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
