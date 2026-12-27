//! Redacted, core-owned contract drift decisions (FR-016).

use thiserror::Error;

use crate::journal::sqlite::ContractPin;
use crate::state::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriftPolicy {
    Reject,
    RequireReview,
    AcceptWithAudit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DriftPolicies {
    pub structural: DriftPolicy,
    pub semantic: DriftPolicy,
}

impl Default for DriftPolicies {
    fn default() -> Self {
        Self {
            structural: DriftPolicy::Reject,
            semantic: DriftPolicy::RequireReview,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriftDecision {
    Exact,
    Reject,
    RequireReview,
    AcceptWithAudit,
    LocalVersionUpdate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriftDiff {
    pub pinned: ContractPin,
    pub observed: ContractPin,
    pub structural_changed: bool,
    pub semantic_changed: bool,
    pub local_changed: bool,
    pub version_changed: bool,
    pub decision: DriftDecision,
}

#[derive(Debug, Error, PartialEq, Eq)]
#[error("invalid contract drift policy")]
pub struct InvalidDriftPolicy;

/// The caller supplies a trusted effect and profile, never MCP annotations.
pub fn compare(
    pinned: &ContractPin,
    observed: &ContractPin,
    effect: Effect,
    development_profile: bool,
    policies: DriftPolicies,
) -> Result<DriftDiff, InvalidDriftPolicy> {
    if (policies.structural == DriftPolicy::AcceptWithAudit
        || policies.semantic == DriftPolicy::AcceptWithAudit)
        && effect != Effect::ReadOnly
        && !development_profile
    {
        return Err(InvalidDriftPolicy);
    }
    let structural_changed =
        pinned.hashes.server_structural_hash != observed.hashes.server_structural_hash;
    let semantic_changed =
        pinned.hashes.server_semantic_hash != observed.hashes.server_semantic_hash;
    let local_changed = pinned.hashes.local_contract_hash != observed.hashes.local_contract_hash;
    let version_changed = pinned.contract_version != observed.contract_version;
    let decision = if structural_changed {
        match policies.structural {
            DriftPolicy::Reject => DriftDecision::Reject,
            DriftPolicy::RequireReview => DriftDecision::RequireReview,
            DriftPolicy::AcceptWithAudit => DriftDecision::AcceptWithAudit,
        }
    } else if semantic_changed {
        match policies.semantic {
            DriftPolicy::Reject => DriftDecision::Reject,
            DriftPolicy::RequireReview => DriftDecision::RequireReview,
            DriftPolicy::AcceptWithAudit => DriftDecision::AcceptWithAudit,
        }
    } else if local_changed {
        if version_changed {
            DriftDecision::LocalVersionUpdate
        } else {
            DriftDecision::Reject
        }
    } else if version_changed {
        DriftDecision::LocalVersionUpdate
    } else {
        DriftDecision::Exact
    };
    Ok(DriftDiff {
        pinned: pinned.clone(),
        observed: observed.clone(),
        structural_changed,
        semantic_changed,
        local_changed,
        version_changed,
        decision,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::ToolContract;
    use crate::fingerprint::compute_contract_hashes;

    fn pin(description: &str, schema: &str, version: &str) -> ContractPin {
        let input = format!(
            "{{\"id\":\"server/tool\",\"name\":\"tool\",\"source_type\":\"MCP\",\"source_id\":\"server\",\"contract_version\":\"{version}\",\"owner\":\"host\",\"description\":\"{description}\",\"input_schema\":{schema}}}"
        );
        ContractPin {
            hashes: compute_contract_hashes(&ToolContract::from_json(input.as_bytes()).unwrap())
                .unwrap(),
            contract_version: version.to_owned(),
        }
    }

    #[test]
    fn structural_change_rejects_and_semantic_change_requires_review() {
        let base = pin("safe", "true", "1");
        let structural = compare(
            &base,
            &pin("safe", "false", "1"),
            Effect::Unknown,
            false,
            DriftPolicies::default(),
        )
        .unwrap();
        assert_eq!(structural.decision, DriftDecision::Reject);
        assert!(structural.structural_changed);
        let semantic = compare(
            &base,
            &pin("changed", "true", "1"),
            Effect::Unknown,
            false,
            DriftPolicies::default(),
        )
        .unwrap();
        assert_eq!(semantic.decision, DriftDecision::RequireReview);
        assert!(semantic.semantic_changed);
    }

    #[test]
    fn relaxed_semantic_policy_needs_read_only_or_development_profile() {
        let base = pin("safe", "true", "1");
        let observed = pin("changed", "true", "1");
        let policies = DriftPolicies {
            semantic: DriftPolicy::AcceptWithAudit,
            ..DriftPolicies::default()
        };
        assert_eq!(
            compare(&base, &observed, Effect::Unknown, false, policies),
            Err(InvalidDriftPolicy)
        );
        assert_eq!(
            compare(&base, &observed, Effect::ReadOnly, false, policies)
                .unwrap()
                .decision,
            DriftDecision::AcceptWithAudit
        );
    }

    #[test]
    fn local_change_requires_version_increment() {
        let base = pin("safe", "true", "1");
        let next = pin("safe", "true", "2");
        assert_eq!(
            compare(
                &base,
                &next,
                Effect::Unknown,
                false,
                DriftPolicies::default()
            )
            .unwrap()
            .decision,
            DriftDecision::LocalVersionUpdate
        );
    }
}
