use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use dispatchguard_core::contract::ToolContract;
use dispatchguard_core::policy::{
    InvocationContext, PolicyDecision, PolicyEvaluator, ToolRegistration,
};
use dispatchguard_core::runtime::{BeginOutcome, Runtime, RuntimeError};
use dispatchguard_core::state::{ExecutionState, TenantId, ToolId};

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
        } else {
            assert!(result.is_ok());
        }
    }
}
