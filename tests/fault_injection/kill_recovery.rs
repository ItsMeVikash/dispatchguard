use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

#[cfg(feature = "fault-injection")]
use dispatchguard_core::audit::EncryptedAuditEvent;
use dispatchguard_core::contract::ToolContract;
#[cfg(feature = "fault-injection")]
use dispatchguard_core::fingerprint::compute_contract_hashes;
#[cfg(feature = "fault-injection")]
use dispatchguard_core::idempotency::IdempotencyBinding;
#[cfg(feature = "fault-injection")]
use dispatchguard_core::journal::sqlite::{ContractPin, DispatchRecord, SqliteJournal};
use dispatchguard_core::policy::{
    InvocationContext, PolicyDecision, PolicyEvaluator, ToolRegistration,
};
use dispatchguard_core::runtime::{BeginOutcome, Runtime, RuntimeError};
use dispatchguard_core::state::{ExecutionState, OutcomeCertainty, TenantId, ToolId};
#[cfg(feature = "fault-injection")]
use dispatchguard_core::state::{InvocationId, ResolutionOutcome, RetryDecision};
#[cfg(feature = "fault-injection")]
use uuid::Uuid;

fn runtime(path: &Path) -> Runtime {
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

fn context() -> InvocationContext {
    InvocationContext {
        principal_id: "alice".to_owned(),
        agent_id: "agent".to_owned(),
        tenant_id: TenantId("tenant".to_owned()),
        metadata: serde_json::Value::Null,
        intent_id: None,
        session_id: None,
        correlation_id: None,
    }
}

#[derive(Debug)]
struct RequireApproval;

impl PolicyEvaluator for RequireApproval {
    fn evaluate(
        &self,
        _: &InvocationContext,
        _: &ToolContract,
        _: &serde_json::Value,
    ) -> PolicyDecision {
        PolicyDecision::RequireApproval
    }
}

#[test]
fn child_checkpoint() {
    let Ok(step) = std::env::var("DG_KILL_STEP") else {
        return;
    };
    let path = std::env::var("DG_JOURNAL_PATH").unwrap();
    let runtime = runtime(Path::new(&path));
    if step == "after-approved-dispatch" {
        runtime.register(ToolRegistration {
            contract: ToolContract::from_json(br#"{"id":"approved","name":"Approved","source_type":"PYTHON_CALLABLE","source_id":"approved","contract_version":"1","owner":"host","input_schema":true}"#).unwrap(),
            allowed_principals: HashSet::from(["alice".to_owned()]),
            policy_version: "v1".to_owned(),
            policy_evaluator: Some(Arc::new(RequireApproval)),
            allowed_approvers: HashMap::from([(
                TenantId("tenant".to_owned()), HashSet::from(["ops".to_owned()]),
            )]),
        }).unwrap();
        let pending = match runtime
            .prepare(
                &ToolId("approved".to_owned()),
                br#"{"x":1}"#,
                "scope",
                &context(),
            )
            .unwrap()
        {
            BeginOutcome::Result(result) => result,
            BeginOutcome::Permit(_) => panic!("approval required"),
        };
        let token = runtime
            .issue_approval(
                &pending.invocation_id,
                &InvocationContext {
                    principal_id: "ops".to_owned(),
                    ..context()
                },
            )
            .unwrap();
        let approved = runtime
            .resume(
                &pending.invocation_id,
                &token,
                br#"{"x":1}"#,
                "scope",
                &context(),
            )
            .unwrap();
        assert!(matches!(approved, BeginOutcome::Permit(_)));
    } else if step != "before" {
        let permit = runtime
            .begin(
                &ToolId("tool".to_owned()),
                br#"{"x":1}"#,
                "scope",
                &context(),
            )
            .unwrap();
        if step == "after-final" {
            runtime.consume_permit(&permit).unwrap();
            runtime
                .finalize(&permit, ExecutionState::Succeeded)
                .unwrap();
        }
    }
    println!("CHECKPOINT_READY");
    std::io::stdout().flush().unwrap();
    let mut input = String::new();
    std::io::stdin().read_line(&mut input).unwrap();
}

#[test]
fn kill_at_journal_checkpoints_recovers_consistently() {
    for step in [
        "before",
        "after-dispatch",
        "after-approved-dispatch",
        "after-final",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "child_checkpoint", "--nocapture"])
            .env("DG_KILL_STEP", step)
            .env("DG_JOURNAL_PATH", &path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut ready = false;
        for line in BufReader::new(stdout).lines() {
            if line.unwrap().contains("CHECKPOINT_READY") {
                ready = true;
                break;
            }
        }
        assert!(ready, "child did not reach checkpoint {step}");
        child.kill().unwrap();
        child.wait().unwrap();
        let runtime = runtime(&path);
        let test_tool = if step == "after-approved-dispatch" {
            "approved"
        } else {
            "tool"
        };
        if step == "after-approved-dispatch" {
            runtime.register(ToolRegistration {
                contract: ToolContract::from_json(br#"{"id":"approved","name":"Approved","source_type":"PYTHON_CALLABLE","source_id":"approved","contract_version":"1","owner":"host","input_schema":true}"#).unwrap(),
                allowed_principals: HashSet::from(["alice".to_owned()]),
                policy_version: dispatchguard_core::policy::BUILTIN_POLICY_VERSION.to_owned(),
                policy_evaluator: None,
                allowed_approvers: Default::default(),
            }).unwrap();
        }
        let result = runtime.begin(
            &ToolId(test_tool.to_owned()),
            br#"{"x":2}"#,
            "scope",
            &context(),
        );
        if step == "after-dispatch" || step == "after-approved-dispatch" {
            assert!(matches!(result, Err(RuntimeError::UnresolvedPriorAction)));
            let state: String = rusqlite::Connection::open(&path)
                .unwrap()
                .query_row("SELECT state FROM invocations LIMIT 1", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(state, ExecutionState::UnknownAfterDispatch.as_db_str());
            assert_eq!(
                OutcomeCertainty::for_state(ExecutionState::UnknownAfterDispatch),
                Some(OutcomeCertainty::Unknown)
            );
        } else {
            assert!(result.is_ok());
        }
    }
}

#[cfg(feature = "fault-injection")]
fn record<'a>(
    invocation_id: &'a InvocationId,
    tenant_id: &'a TenantId,
    tool_id: &'a ToolId,
) -> DispatchRecord<'a> {
    DispatchRecord {
        invocation_id,
        tenant_id,
        tool_id,
        scope_hmac: &[1, 2, 3],
        arguments_hmac: &[4, 5, 6],
        hmac_key_id: "key-1",
        effectful: true,
        failure_unknown: true,
    }
}

#[cfg(feature = "fault-injection")]
fn retry_pin() -> ContractPin {
    let contract = ToolContract::from_json(
        br#"{"id":"tool","name":"Tool","source_type":"MCP","source_id":"server","contract_version":"1","owner":"host","input_schema":true}"#,
    )
    .unwrap();
    ContractPin {
        hashes: compute_contract_hashes(&contract).unwrap(),
        contract_version: "1".to_owned(),
    }
}

#[cfg(feature = "fault-injection")]
fn retry_binding() -> IdempotencyBinding {
    let mut host = context();
    host.intent_id = Some("intent".to_owned());
    IdempotencyBinding::derive(
        &[7; 32],
        Uuid::nil(),
        &host,
        &ToolId("tool".to_owned()),
        &serde_json::json!({"a":1}),
    )
    .unwrap()
}

#[cfg(feature = "fault-injection")]
fn retry_audit() -> EncryptedAuditEvent {
    EncryptedAuditEvent {
        event_id: Uuid::new_v4(),
        tenant_id: TenantId("tenant".to_owned()),
        key_id: "key-1".to_owned(),
        nonce: [1; 24],
        ciphertext: vec![2; 64],
    }
}

#[cfg(feature = "fault-injection")]
#[test]
fn journal_step_child() {
    let Ok(point) = std::env::var("DG_JOURNAL_CHECKPOINT") else {
        return;
    };
    let path = std::env::var("DG_JOURNAL_PATH").unwrap();
    let journal = SqliteJournal::open(Path::new(&path), "key-1").unwrap();
    let invocation_id = InvocationId("invocation".to_owned());
    let tenant_id = TenantId("tenant".to_owned());
    let tool_id = ToolId("tool".to_owned());
    match point.split(':').next() {
        Some("dispatch") => {
            let item = record(&invocation_id, &tenant_id, &tool_id);
            if point == "dispatch:after-nonce" {
                journal.record_approved_dispatching(&item, "nonce").unwrap();
            } else if point == "dispatch:after-audit" {
                let audit = dispatchguard_core::audit::EncryptedAuditEvent {
                    event_id: uuid::Uuid::new_v4(),
                    tenant_id: tenant_id.clone(),
                    key_id: "key-1".to_owned(),
                    nonce: [1; 24],
                    ciphertext: vec![2; 32],
                };
                journal
                    .record_dispatching_with_audit(&item, &audit)
                    .unwrap();
            } else {
                journal.record_dispatching(&item).unwrap();
            }
        }
        Some("retry") => {
            journal
                .record_mcp_retry_dispatching(
                    &record(&invocation_id, &tenant_id, &tool_id),
                    &retry_pin(),
                    &retry_binding(),
                    2,
                    true,
                    &retry_audit(),
                )
                .unwrap();
        }
        Some("finalize") => {
            journal
                .finalize(
                    &invocation_id,
                    ExecutionState::UnknownAfterDispatch,
                    RetryDecision::DenyRetry,
                    true,
                )
                .unwrap();
        }
        Some("recover") => {
            journal.recover().unwrap();
        }
        Some("resolve") => {
            let id = journal
                .unresolved_record_id(&invocation_id)
                .unwrap()
                .unwrap();
            journal
                .resolve(id, &tenant_id, "operator", ResolutionOutcome::NotApplied)
                .unwrap();
        }
        _ => panic!("unknown test checkpoint"),
    }
}

#[cfg(feature = "fault-injection")]
#[test]
fn kill_at_each_sqlite_transaction_step_rolls_back_or_recovers() {
    const POINTS: &[&str] = &[
        "dispatch:after-guard",
        "dispatch:after-nonce",
        "dispatch:after-insert",
        "dispatch:after-audit",
        "finalize:after-update",
        "finalize:after-guard",
        "recover:after-guard",
        "recover:after-update",
        "resolve:after-update",
        "resolve:after-invocation-update",
    ];
    for &point in POINTS {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal.sqlite");
        let invocation_id = InvocationId("invocation".to_owned());
        let tenant_id = TenantId("tenant".to_owned());
        let tool_id = ToolId("tool".to_owned());
        if !point.starts_with("dispatch:") {
            let journal = SqliteJournal::open(&path, "key-1").unwrap();
            journal
                .record_dispatching(&record(&invocation_id, &tenant_id, &tool_id))
                .unwrap();
            if point.starts_with("resolve:") {
                journal
                    .finalize(
                        &invocation_id,
                        ExecutionState::UnknownAfterDispatch,
                        RetryDecision::DenyRetry,
                        true,
                    )
                    .unwrap();
            }
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "journal_step_child", "--nocapture"])
            .env("DG_JOURNAL_CHECKPOINT", point)
            .env("DG_JOURNAL_PATH", &path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let marker = format!("JOURNAL_CHECKPOINT_READY:{point}");
        let reached = BufReader::new(stdout)
            .lines()
            .any(|line| line.unwrap().contains(&marker));
        assert!(reached, "child did not reach {point}");
        child.kill().unwrap();
        child.wait().unwrap();

        let journal = SqliteJournal::open(&path, "key-1").unwrap();
        journal.recover().unwrap();
        let connection = rusqlite::Connection::open(&path).unwrap();
        let counts: (i64, i64, i64, i64) = connection
            .query_row(
                "SELECT (SELECT COUNT(*) FROM invocations),
                        (SELECT COUNT(*) FROM approval_nonces),
                        (SELECT COUNT(*) FROM audit_spool),
                        (SELECT COUNT(*) FROM dispatch_attempts)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        if point.starts_with("dispatch:") {
            assert_eq!(counts, (0, 0, 0, 0), "{point}");
            assert!(
                !journal
                    .has_unresolved(&tenant_id, &tool_id, &[1, 2, 3])
                    .unwrap()
            );
        } else {
            assert_eq!(counts, (1, 0, 0, 1), "{point}");
            let (state, unknown): (String, bool) = connection
                .query_row(
                    "SELECT state, unknown_flag FROM invocations WHERE invocation_id='invocation'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            assert_eq!(state, "UNKNOWN_AFTER_DISPATCH", "{point}");
            assert!(unknown, "{point}");
            let attempt_state: String = connection
                .query_row(
                    "SELECT state FROM dispatch_attempts WHERE invocation_id='invocation'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(attempt_state, "UNKNOWN_AFTER_DISPATCH", "{point}");
            assert!(
                journal
                    .has_unresolved(&tenant_id, &tool_id, &[1, 2, 3])
                    .unwrap(),
                "{point}"
            );
        }
    }
}

#[cfg(feature = "fault-injection")]
#[test]
fn journal_write_failure_child() {
    let Ok(phase) = std::env::var("DG_JOURNAL_FAIL_AT") else {
        return;
    };
    let path = std::env::var("DG_JOURNAL_PATH").unwrap();
    let path = Path::new(&path);
    let handle = runtime(path);
    match phase.as_str() {
        "dispatch:before-commit" => {
            let result = handle.begin(
                &ToolId("tool".to_owned()),
                br#"{"x":1}"#,
                "scope",
                &context(),
            );
            assert!(matches!(result, Err(RuntimeError::JournalBeforeDispatch)));
            let reader = rusqlite::Connection::open(path).unwrap();
            let rows: i64 = reader
                .query_row("SELECT COUNT(*) FROM invocations", [], |row| row.get(0))
                .unwrap();
            assert_eq!(rows, 0);
        }
        "finalize:before-commit" => {
            let permit = handle
                .begin(
                    &ToolId("tool".to_owned()),
                    br#"{"x":1}"#,
                    "scope",
                    &context(),
                )
                .unwrap();
            handle.consume_permit(&permit).unwrap();
            let result = handle.finalize(&permit, ExecutionState::Succeeded).unwrap();
            assert_eq!(result.state, ExecutionState::UnknownAfterDispatch);
            assert!(result.unknown);
            drop(handle);
            let recovered = runtime(path);
            let blocked = recovered.begin(
                &ToolId("tool".to_owned()),
                br#"{"x":2}"#,
                "scope",
                &context(),
            );
            assert!(matches!(blocked, Err(RuntimeError::UnresolvedPriorAction)));
        }
        _ => panic!("unknown fault phase"),
    }
}

#[cfg(feature = "fault-injection")]
#[test]
fn injected_sqlite_full_readonly_and_busy_preserve_dispatch_boundary() {
    for phase in ["dispatch:before-commit", "finalize:before-commit"] {
        for kind in ["FULL", "READONLY", "BUSY"] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("journal.sqlite");
            let status = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "journal_write_failure_child", "--nocapture"])
                .env("DG_JOURNAL_FAIL_AT", phase)
                .env("DG_JOURNAL_FAIL_KIND", kind)
                .env("DG_JOURNAL_PATH", &path)
                .status()
                .unwrap();
            assert!(status.success(), "{phase} {kind}");
        }
    }
}

#[cfg(feature = "fault-injection")]
#[test]
fn kill_during_retry_audit_commit_preserves_prior_unknown_and_guard() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let journal = SqliteJournal::open(&path, "key-1").unwrap();
    let invocation = InvocationId("invocation".to_owned());
    let tenant = TenantId("tenant".to_owned());
    let tool = ToolId("tool".to_owned());
    journal
        .review_contract_pin(
            &tenant,
            &tool,
            None,
            &retry_pin(),
            "reviewer",
            &retry_audit(),
        )
        .unwrap();
    journal
        .record_mcp_dispatching_with_audit(
            &record(&invocation, &tenant, &tool),
            None,
            &retry_audit(),
            &retry_pin(),
            Some(&retry_binding()),
        )
        .unwrap();
    journal
        .finalize(
            &invocation,
            ExecutionState::UnknownAfterDispatch,
            RetryDecision::DenyRetry,
            true,
        )
        .unwrap();
    drop(journal);
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "journal_step_child", "--nocapture"])
        .env("DG_JOURNAL_CHECKPOINT", "retry:after-audit")
        .env("DG_JOURNAL_PATH", &path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let reached = BufReader::new(stdout).lines().any(|line| {
        line.unwrap()
            .contains("JOURNAL_CHECKPOINT_READY:retry:after-audit")
    });
    assert!(reached);
    child.kill().unwrap();
    child.wait().unwrap();
    let journal = SqliteJournal::open(&path, "key-1").unwrap();
    assert_eq!(journal.recover().unwrap(), 0);
    assert!(journal.has_unresolved(&tenant, &tool, &[1, 2, 3]).unwrap());
    let connection = rusqlite::Connection::open(&path).unwrap();
    let (state, attempts, audit): (String, i64, i64) = connection
        .query_row(
            "SELECT state,
                    (SELECT COUNT(*) FROM dispatch_attempts),
                    (SELECT COUNT(*) FROM audit_spool)
             FROM invocations WHERE invocation_id='invocation'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (state.as_str(), attempts, audit),
        ("UNKNOWN_AFTER_DISPATCH", 1, 2)
    );
}
