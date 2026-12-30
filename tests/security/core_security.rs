use std::collections::HashSet;

use dispatchguard_core::audit::{AuditCipher, EncryptedAuditEvent};
use dispatchguard_core::canonical::{CanonicalizationError, canonicalize_strict_json};
use dispatchguard_core::contract::{ContractEffect, ToolContract};
use dispatchguard_core::drift::DriftPolicies;
use dispatchguard_core::journal::sqlite::{ContractPin, SqliteJournal};
use dispatchguard_core::policy::{InvocationContext, ToolRegistration};
use dispatchguard_core::retry::McpEvidence;
use dispatchguard_core::runtime::{Runtime, RuntimeError};
use dispatchguard_core::state::{Effect, ExecutionState, OutcomeCertainty, TenantId, ToolId};
use rusqlite::Connection;
use uuid::Uuid;

fn runtime(path: &std::path::Path) -> Runtime {
    let runtime = Runtime::open(path, "key-1".to_owned(), vec![7; 32], HashSet::new()).unwrap();
    runtime
        .register(ToolRegistration {
            contract: ToolContract::from_json(br#"{"id":"tool","name":"Tool","source_type":"PYTHON_CALLABLE","source_id":"tool","contract_version":"1","owner":"host","input_schema":true}"#).unwrap(),
            allowed_principals: HashSet::from(["alice".to_owned()]),
            policy_version: dispatchguard_core::policy::BUILTIN_POLICY_VERSION.to_owned(),
            policy_evaluator: None,
            allowed_approvers: Default::default(),
        })
        .unwrap();
    runtime
}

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
fn untrusted_annotation_cannot_lower_unknown_effect() {
    let contract = ToolContract::from_json(br#"{"id":"tool","name":"Tool","source_type":"MCP","source_id":"server","contract_version":"1","owner":"host","input_schema":true,"annotations":{"readOnlyHint":true}}"#).unwrap();
    assert_eq!(contract.effect(), ContractEffect::Unknown);
    assert!(Effect::from(contract.effect()).is_effectful());
}

#[test]
fn invalid_contract_error_redacts_canary() {
    let canary = "CONTRACT_CANARY_911c";
    let input = format!(
        "{{\"id\":\"tool\",\"name\":\"Tool\",\"source_type\":\"PYTHON_CALLABLE\",\"source_id\":\"fn\",\"contract_version\":\"1\",\"owner\":\"host\",\"input_schema\":{{\"{canary}\":1,\"{canary}\":2}}}}"
    );
    let error = ToolContract::from_json(input.as_bytes()).unwrap_err();
    assert!(!error.to_string().contains(canary));
}

#[test]
fn canonicalization_error_redacts_invalid_secret_input() {
    let canary = "SECRET_CANARY_1047";
    let input = format!("{{\"secret\":\"{canary}\",\"secret\":0}}");
    let error = canonicalize_strict_json(input.as_bytes()).unwrap_err();
    assert_eq!(error, CanonicalizationError::InvalidInput);
    assert!(!error.to_string().contains(canary));
    assert!(!format!("{error:?}").contains(canary));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let runtime = runtime(&path);
    assert!(matches!(
        runtime.begin(
            &ToolId("tool".to_owned()),
            input.as_bytes(),
            "scope",
            &context("alice"),
        ),
        Err(RuntimeError::InvalidInvocation)
    ));
    let connection = Connection::open(path).unwrap();
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn denied_call_does_not_get_a_permit_or_journal_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let runtime = runtime(&path);
    let result = runtime.begin(
        &ToolId("tool".to_owned()),
        br#"{"value":1}"#,
        "scope",
        &context("bob"),
    );
    assert!(matches!(result, Err(RuntimeError::Denied)));
    let connection = Connection::open(path).unwrap();
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn canary_arguments_and_scope_do_not_enter_journal_rows() {
    let canary = "SECRET_CANARY_1047";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let runtime = runtime(&path);
    let permit = runtime
        .begin(
            &ToolId("tool".to_owned()),
            format!("{{\"secret\":\"{canary}\"}}").as_bytes(),
            canary,
            &context("alice"),
        )
        .unwrap();
    runtime.consume_permit(&permit).unwrap();
    let result = runtime
        .finalize(&permit, ExecutionState::UnknownAfterDispatch)
        .unwrap();
    assert!(!format!("{:?}", result.audit_event).contains(canary));
    let connection = Connection::open(path).unwrap();
    let row: String = connection
        .query_row(
            "SELECT invocation_id || tenant_id || tool_id || hmac_key_id || state ||
             hex(scope_hmac) || hex(arguments_hmac) FROM invocations LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!row.contains(canary));
    let (events, encrypted): (i64, Vec<u8>) = connection
        .query_row(
            "SELECT COUNT(*), ciphertext FROM audit_spool LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(events, 2);
    assert!(
        !encrypted
            .windows(canary.len())
            .any(|part| part == canary.as_bytes())
    );
    let stored: EncryptedAuditEvent = connection
        .query_row(
            "SELECT event_id, tenant_id, key_id, nonce, ciphertext FROM audit_spool LIMIT 1",
            [],
            |row| {
                let event_id: String = row.get(0)?;
                let nonce: Vec<u8> = row.get(3)?;
                Ok(EncryptedAuditEvent {
                    event_id: Uuid::parse_str(&event_id).unwrap(),
                    tenant_id: TenantId(row.get(1)?),
                    key_id: row.get(2)?,
                    nonce: nonce.try_into().unwrap(),
                    ciphertext: row.get(4)?,
                })
            },
        )
        .unwrap();
    let plaintext = AuditCipher::from_root_key(&[7; 32])
        .unwrap()
        .decrypt(&stored)
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&plaintext).unwrap();
    assert!(
        body["execution_state"] == "DISPATCHING"
            || body["execution_state"] == "UNKNOWN_AFTER_DISPATCH"
    );
    assert_eq!(body["tenant_id"], "tenant");
    assert!(body["server_structural_hash"].as_str().unwrap().len() == 64);
    assert!(!String::from_utf8(plaintext).unwrap().contains(canary));
}

#[test]
fn full_audit_spool_fails_closed_before_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let runtime = runtime(&path);
    let connection = Connection::open(&path).unwrap();
    connection
        .execute(
            "INSERT INTO audit_spool(
               event_id, tenant_id, key_id, nonce, ciphertext, encrypted_bytes
             ) VALUES ('filler', 'tenant', 'key-1', zeroblob(24), zeroblob(1), ?1)",
            [16 * 1024 * 1024_i64],
        )
        .unwrap();
    let result = runtime.begin(
        &ToolId("tool".to_owned()),
        br#"{"secret":"CANARY_AUDIT_FULL"}"#,
        "scope",
        &context("alice"),
    );
    assert!(matches!(result, Err(RuntimeError::JournalBeforeDispatch)));
    let rows: i64 = connection
        .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn audit_drain_is_tenant_scoped_and_ack_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let runtime = runtime(&path);
    let _permit = runtime
        .begin(
            &ToolId("tool".to_owned()),
            br#"{"value":1}"#,
            "scope",
            &context("alice"),
        )
        .unwrap();
    let tenant = TenantId("tenant".to_owned());
    let other = TenantId("other".to_owned());
    assert!(runtime.drain_audit(&other, 10).unwrap().is_empty());
    let first = runtime.drain_audit(&tenant, 10).unwrap();
    let second = runtime.drain_audit(&tenant, 10).unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].event_id, second[0].event_id);
    assert_eq!(runtime.audit_health().unwrap().pending_events, 1);
    assert_eq!(runtime.ack_audit(&other, &[first[0].event_id]).unwrap(), 0);
    assert_eq!(runtime.ack_audit(&tenant, &[first[0].event_id]).unwrap(), 1);
    assert_eq!(runtime.ack_audit(&tenant, &[first[0].event_id]).unwrap(), 0);
    assert_eq!(runtime.audit_health().unwrap().pending_events, 0);
}

#[test]
fn post_dispatch_audit_spool_failure_preserves_execution_certainty() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let runtime = runtime(&path);
    let permit = runtime
        .begin(
            &ToolId("tool".to_owned()),
            br#"{"value":1}"#,
            "scope",
            &context("alice"),
        )
        .unwrap();
    runtime.consume_permit(&permit).unwrap();
    let connection = Connection::open(&path).unwrap();
    connection
        .execute(
            "INSERT INTO audit_spool(
               event_id, tenant_id, key_id, nonce, ciphertext, encrypted_bytes
             ) VALUES ('filler', 'tenant', 'key-1', zeroblob(24), zeroblob(1), ?1)",
            [16 * 1024 * 1024_i64],
        )
        .unwrap();
    let result = runtime
        .finalize(&permit, ExecutionState::Succeeded)
        .unwrap();
    assert_eq!(result.state, ExecutionState::Succeeded);
    assert!(!result.unknown);
    assert!(runtime.audit_health().unwrap().delivery_degraded);
}

#[test]
fn post_dispatch_audit_spool_failure_preserves_unknown_and_guard() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let runtime = runtime(&path);
    let permit = runtime
        .begin(
            &ToolId("tool".to_owned()),
            br#"{"value":1}"#,
            "scope",
            &context("alice"),
        )
        .unwrap();
    runtime.consume_permit(&permit).unwrap();
    let connection = Connection::open(&path).unwrap();
    connection
        .execute(
            "INSERT INTO audit_spool(
               event_id, tenant_id, key_id, nonce, ciphertext, encrypted_bytes
             ) VALUES ('filler', 'tenant', 'key-1', zeroblob(24), zeroblob(1), ?1)",
            [16 * 1024 * 1024_i64],
        )
        .unwrap();
    let result = runtime
        .finalize(&permit, ExecutionState::UnknownAfterDispatch)
        .unwrap();
    assert_eq!(result.state, ExecutionState::UnknownAfterDispatch);
    assert!(result.unknown);
    assert!(runtime.audit_health().unwrap().delivery_degraded);
    assert!(matches!(
        runtime.begin(
            &ToolId("tool".to_owned()),
            br#"{"value":2}"#,
            "scope",
            &context("alice"),
        ),
        Err(RuntimeError::UnresolvedPriorAction)
    ));
}

#[test]
fn mcp_dispatch_requires_exact_durable_tenant_pin() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let runtime = Runtime::open(&path, "key-1".to_owned(), vec![7; 32], HashSet::new()).unwrap();
    let contract = ToolContract::from_json(
        br#"{"id":"server/tool","name":"tool","source_type":"MCP","source_id":"server-target","contract_version":"1","owner":"host","input_schema":true}"#,
    )
    .unwrap();
    let hashes = runtime
        .register(ToolRegistration {
            contract,
            allowed_principals: HashSet::from(["alice".to_owned()]),
            policy_version: dispatchguard_core::policy::BUILTIN_POLICY_VERSION.to_owned(),
            policy_evaluator: None,
            allowed_approvers: Default::default(),
        })
        .unwrap();
    let tool = ToolId("server/tool".to_owned());
    assert!(matches!(
        runtime.begin(&tool, br#"{}"#, "scope", &context("alice")),
        Err(RuntimeError::Denied)
    ));
    let journal = SqliteJournal::open(&path, "key-1").unwrap();
    let pin = ContractPin {
        hashes,
        contract_version: "1".to_owned(),
    };
    let audit = EncryptedAuditEvent {
        event_id: Uuid::new_v4(),
        tenant_id: TenantId("tenant".to_owned()),
        key_id: "key-1".to_owned(),
        nonce: [1; 24],
        ciphertext: vec![2; 64],
    };
    assert!(
        journal
            .review_contract_pin(
                &TenantId("tenant".to_owned()),
                &tool,
                None,
                &pin,
                "reviewer",
                &audit,
            )
            .unwrap()
    );
    assert!(
        runtime
            .begin(&tool, br#"{}"#, "scope", &context("alice"))
            .is_ok()
    );
    let tenant = TenantId("tenant".to_owned());
    runtime
        .configure_mcp_review(
            &tenant,
            &tool,
            HashSet::from(["reviewer".to_owned()]),
            DriftPolicies::default(),
            false,
        )
        .unwrap();
    let mut changed = pin;
    changed.contract_version = "2".to_owned();
    runtime
        .observe_mcp_contract(&tenant, &tool, changed)
        .unwrap();
    assert!(matches!(
        runtime.begin(&tool, br#"{}"#, "scope", &context("alice")),
        Err(RuntimeError::Denied)
    ));
}

#[test]
fn mcp_review_rejects_wrong_reviewer_tenant_and_stale_observation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let runtime = Runtime::open(&path, "key-1".to_owned(), vec![7; 32], HashSet::new()).unwrap();
    let contract = ToolContract::from_json(
        br#"{"id":"server/tool","name":"tool","source_type":"MCP","source_id":"server-target","contract_version":"1","owner":"host","input_schema":true}"#,
    )
    .unwrap();
    let hashes = runtime
        .register(ToolRegistration {
            contract,
            allowed_principals: HashSet::from(["alice".to_owned()]),
            policy_version: dispatchguard_core::policy::BUILTIN_POLICY_VERSION.to_owned(),
            policy_evaluator: None,
            allowed_approvers: Default::default(),
        })
        .unwrap();
    let tool = ToolId("server/tool".to_owned());
    let tenant = TenantId("tenant".to_owned());
    let other = TenantId("other".to_owned());
    runtime
        .configure_mcp_review(
            &tenant,
            &tool,
            HashSet::from(["reviewer-a".to_owned()]),
            DriftPolicies::default(),
            false,
        )
        .unwrap();
    let first = ContractPin {
        hashes,
        contract_version: "1".to_owned(),
    };
    runtime
        .observe_mcp_contract(&tenant, &tool, first.clone())
        .unwrap();
    assert!(matches!(
        runtime.review_mcp_contract(&tenant, &tool, "reviewer-b", None, &first),
        Err(RuntimeError::Denied)
    ));
    assert!(matches!(
        runtime.review_mcp_contract(&other, &tool, "reviewer-a", None, &first),
        Err(RuntimeError::Denied)
    ));
    let mut newer = first.clone();
    newer.contract_version = "2".to_owned();
    runtime
        .observe_mcp_contract(&tenant, &tool, newer.clone())
        .unwrap();
    assert!(
        !runtime
            .review_mcp_contract(&tenant, &tool, "reviewer-a", None, &first)
            .unwrap()
    );
    assert!(
        runtime
            .review_mcp_contract(&tenant, &tool, "reviewer-a", None, &newer)
            .unwrap()
    );
    let journal = SqliteJournal::open(&path, "key-1").unwrap();
    assert_eq!(journal.contract_pin(&other, &tool).unwrap(), None);
    assert_eq!(journal.contract_pin(&tenant, &tool).unwrap(), Some(newer));
}

#[test]
fn mcp_idempotency_conflict_is_durable_and_canonical() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let contract_json = br#"{"id":"server/tool","name":"tool","source_type":"MCP","source_id":"server-target","contract_version":"1","owner":"host","input_schema":true,"idempotency":{"mode":"HEADER","parameter":"Idempotency-Key","guarantee":"NONE"}}"#;
    let open = || {
        let runtime =
            Runtime::open(&path, "key-1".to_owned(), vec![7; 32], HashSet::new()).unwrap();
        let hashes = runtime
            .register(ToolRegistration {
                contract: ToolContract::from_json(contract_json).unwrap(),
                allowed_principals: HashSet::from(["alice".to_owned()]),
                policy_version: dispatchguard_core::policy::BUILTIN_POLICY_VERSION.to_owned(),
                policy_evaluator: None,
                allowed_approvers: Default::default(),
            })
            .unwrap();
        (runtime, hashes)
    };
    let (runtime, hashes) = open();
    let tool = ToolId("server/tool".to_owned());
    let tenant = TenantId("tenant".to_owned());
    let journal = SqliteJournal::open(&path, "key-1").unwrap();
    let pin = ContractPin {
        hashes,
        contract_version: "1".to_owned(),
    };
    let audit = EncryptedAuditEvent {
        event_id: Uuid::new_v4(),
        tenant_id: tenant.clone(),
        key_id: "key-1".to_owned(),
        nonce: [1; 24],
        ciphertext: vec![2; 64],
    };
    journal
        .review_contract_pin(&tenant, &tool, None, &pin, "reviewer", &audit)
        .unwrap();
    let mut host = context("alice");
    host.intent_id = Some("trusted-intent".to_owned());
    let first = runtime
        .begin(&tool, br#"{"a":1,"b":2}"#, "scope", &host)
        .unwrap();
    runtime.consume_permit(&first).unwrap();
    runtime
        .finalize_mcp(&first, McpEvidence::ToolResult { is_error: false }, false)
        .unwrap();
    drop(runtime);
    let (restarted, _) = open();
    let reordered = restarted
        .begin(&tool, br#"{"b":2,"a":1}"#, "scope", &host)
        .unwrap();
    restarted.consume_permit(&reordered).unwrap();
    restarted
        .finalize_mcp(
            &reordered,
            McpEvidence::ToolResult { is_error: false },
            false,
        )
        .unwrap();
    assert!(matches!(
        restarted.begin(&tool, br#"{"a":3,"b":2}"#, "scope", &host),
        Err(RuntimeError::IdempotencyConflict)
    ));
    let connection = Connection::open(&path).unwrap();
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 2);
}

#[test]
fn mcp_same_invocation_retry_keeps_new_calls_guarded_until_success() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let runtime = Runtime::open(&path, "key-1".to_owned(), vec![7; 32], HashSet::new()).unwrap();
    let contract = ToolContract::from_json(
        br#"{"id":"server/tool","name":"tool","source_type":"MCP","source_id":"server-target","contract_version":"1","owner":"host","input_schema":true,"idempotency":{"mode":"HEADER","parameter":"Idempotency-Key","guarantee":"PROVIDER_ENFORCED","window_ms":60000}}"#,
    )
    .unwrap();
    let hashes = runtime
        .register(ToolRegistration {
            contract,
            allowed_principals: HashSet::from(["alice".to_owned()]),
            policy_version: dispatchguard_core::policy::BUILTIN_POLICY_VERSION.to_owned(),
            policy_evaluator: None,
            allowed_approvers: Default::default(),
        })
        .unwrap();
    let tool = ToolId("server/tool".to_owned());
    let tenant = TenantId("tenant".to_owned());
    let pin = ContractPin {
        hashes,
        contract_version: "1".to_owned(),
    };
    SqliteJournal::open(&path, "key-1")
        .unwrap()
        .review_contract_pin(
            &tenant,
            &tool,
            None,
            &pin,
            "reviewer",
            &EncryptedAuditEvent {
                event_id: Uuid::new_v4(),
                tenant_id: tenant.clone(),
                key_id: "key-1".to_owned(),
                nonce: [1; 24],
                ciphertext: vec![2; 64],
            },
        )
        .unwrap();
    let mut host = context("alice");
    host.intent_id = Some("trusted-intent".to_owned());
    let first = runtime.begin(&tool, br#"{"a":1}"#, "scope", &host).unwrap();
    runtime.consume_permit(&first).unwrap();
    let unknown = runtime
        .finalize_mcp(&first, McpEvidence::TransportInterrupted, false)
        .unwrap();
    assert!(unknown.unknown);
    let restarted = Runtime::open(&path, "key-1".to_owned(), vec![7; 32], HashSet::new()).unwrap();
    assert!(matches!(
        restarted.authorize_mcp_retry(&first, br#"{"a":1}"#, "scope", &host),
        Err(RuntimeError::Denied)
    ));
    drop(restarted);
    assert!(matches!(
        runtime.begin(&tool, br#"{"a":1}"#, "scope", &host),
        Err(RuntimeError::UnresolvedPriorAction)
    ));
    assert!(matches!(
        runtime.authorize_mcp_retry(&first, br#"{"a":2}"#, "scope", &host),
        Err(RuntimeError::IdempotencyConflict)
    ));
    assert!(matches!(
        runtime.authorize_mcp_retry(&first, br#"{"a":1}"#, "other-scope", &host),
        Err(RuntimeError::Denied)
    ));
    let retry = runtime
        .authorize_mcp_retry(&first, br#"{"a":1}"#, "scope", &host)
        .unwrap();
    assert!(matches!(
        runtime.authorize_mcp_retry(&first, br#"{"a":1}"#, "scope", &host),
        Err(RuntimeError::InvalidPermit)
    ));
    assert!(matches!(
        runtime.begin(&tool, br#"{"a":1}"#, "scope", &host),
        Err(RuntimeError::UnresolvedPriorAction)
    ));
    runtime.consume_permit(&retry).unwrap();
    let success = runtime
        .finalize_mcp(&retry, McpEvidence::ToolResult { is_error: false }, false)
        .unwrap();
    assert_eq!(success.state, ExecutionState::Succeeded);
    assert!(!success.unknown);
    assert!(runtime.begin(&tool, br#"{"a":1}"#, "scope", &host).is_ok());
    let connection = Connection::open(&path).unwrap();
    let attempts: i64 = connection
        .query_row("SELECT COUNT(*) FROM dispatch_attempts", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(attempts, 3);
}

#[test]
fn mcp_safe_retry_matrix_needs_no_provider_assertion() {
    for (effect, semantics, policy, first_state) in [
        (
            "WRITE",
            "UNKNOWN",
            serde_json::json!({"allow_proven_pre_dispatch":true}),
            ExecutionState::FailedPreDispatch,
        ),
        (
            "WRITE",
            "ATOMIC",
            serde_json::json!({"allow_atomic_reported_failure":true}),
            ExecutionState::FailedReported,
        ),
        (
            "READ_ONLY",
            "UNKNOWN",
            serde_json::json!({"allow_read_only_unknown":true}),
            ExecutionState::UnknownAfterDispatch,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let runtime =
            Runtime::open(&path, "key-1".to_owned(), vec![7; 32], HashSet::new()).unwrap();
        let raw = serde_json::json!({
            "id":"server/tool", "name":"tool", "source_type":"MCP",
            "source_id":"server", "contract_version":"1", "owner":"host",
            "input_schema":true, "effect":effect,
            "failure_semantics":semantics, "retry_policy":policy,
        });
        let hashes = runtime
            .register(ToolRegistration {
                contract: ToolContract::from_json(&serde_json::to_vec(&raw).unwrap()).unwrap(),
                allowed_principals: HashSet::from(["alice".to_owned()]),
                policy_version: dispatchguard_core::policy::BUILTIN_POLICY_VERSION.to_owned(),
                policy_evaluator: None,
                allowed_approvers: Default::default(),
            })
            .unwrap();
        let tool = ToolId("server/tool".to_owned());
        let tenant = TenantId("tenant".to_owned());
        SqliteJournal::open(&path, "key-1")
            .unwrap()
            .review_contract_pin(
                &tenant,
                &tool,
                None,
                &ContractPin {
                    hashes,
                    contract_version: "1".to_owned(),
                },
                "reviewer",
                &EncryptedAuditEvent {
                    event_id: Uuid::new_v4(),
                    tenant_id: tenant.clone(),
                    key_id: "key-1".to_owned(),
                    nonce: [1; 24],
                    ciphertext: vec![2; 64],
                },
            )
            .unwrap();
        let host = context("alice");
        let first = runtime.begin(&tool, br#"{"a":1}"#, "scope", &host).unwrap();
        runtime.consume_permit(&first).unwrap();
        let evidence = match first_state {
            ExecutionState::FailedPreDispatch => McpEvidence::ProvenLocalBeforeWrite,
            ExecutionState::FailedReported => McpEvidence::ToolResult { is_error: true },
            ExecutionState::UnknownAfterDispatch => McpEvidence::TransportInterrupted,
            _ => panic!("test case must be a retryable MCP outcome"),
        };
        runtime.finalize_mcp(&first, evidence, false).unwrap();
        let retry = runtime
            .authorize_mcp_retry(&first, br#"{"a":1}"#, "scope", &host)
            .unwrap();
        runtime.consume_permit(&retry).unwrap();
        assert_eq!(
            runtime
                .finalize_mcp(&retry, McpEvidence::ToolResult { is_error: false }, false)
                .unwrap()
                .state,
            ExecutionState::Succeeded
        );
    }
}

#[test]
fn failed_final_write_reports_unknown_and_recovery_blocks_replay() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let active = runtime(&path);
    let permit = active
        .begin(
            &ToolId("tool".to_owned()),
            br#"{"value":1}"#,
            "scope",
            &context("alice"),
        )
        .unwrap();
    active.consume_permit(&permit).unwrap();
    let locker = Connection::open(&path).unwrap();
    locker.execute_batch("BEGIN IMMEDIATE").unwrap();
    let result = active.finalize(&permit, ExecutionState::Succeeded).unwrap();
    assert_eq!(result.state, ExecutionState::UnknownAfterDispatch);
    assert!(result.unknown);
    assert_eq!(result.outcome_certainty, Some(OutcomeCertainty::Unknown));
    assert_eq!(result.audit_event_id, result.audit_event.event_id);
    assert_eq!(result.retry_decision.as_db_str(), "DENY_RETRY");
    locker.execute_batch("ROLLBACK").unwrap();
    drop(active);
    let recovered = runtime(&path);
    assert!(matches!(
        recovered.begin(
            &ToolId("tool".to_owned()),
            br#"{"value":2}"#,
            "scope",
            &context("alice"),
        ),
        Err(RuntimeError::UnresolvedPriorAction)
    ));
}

#[test]
fn public_result_fields_cannot_weaken_unknown_effect_replay_guard() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let runtime = runtime(&path);
    let tool = ToolId("tool".to_owned());
    let permit = runtime
        .begin(&tool, br#"{"amount":1}"#, "same-scope", &context("alice"))
        .unwrap();
    runtime.consume_permit(&permit).unwrap();
    let result = runtime
        .finalize(&permit, ExecutionState::FailedReported)
        .unwrap();
    assert_eq!(
        result.outcome_certainty,
        Some(OutcomeCertainty::ReportedFailure)
    );
    assert!(result.effect_uncertain && result.do_not_retry);
    assert!(result.unresolved_record_id.is_some());
    assert!(matches!(
        runtime.begin(&tool, br#"{"amount":2}"#, "same-scope", &context("alice")),
        Err(RuntimeError::UnresolvedPriorAction)
    ));
    let rows: i64 = Connection::open(&path)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1);
}
