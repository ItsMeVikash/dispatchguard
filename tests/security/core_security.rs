use std::collections::HashSet;

use dispatchguard_core::canonical::{CanonicalizationError, canonicalize_strict_json};
use dispatchguard_core::contract::{ContractEffect, ToolContract};
use dispatchguard_core::policy::{InvocationContext, ToolRegistration};
use dispatchguard_core::runtime::{Runtime, RuntimeError};
use dispatchguard_core::state::{Effect, ExecutionState, TenantId, ToolId};
use rusqlite::Connection;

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
