use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use dispatchguard_core::contract::ToolContract;
use dispatchguard_core::policy::{InvocationContext, ToolRegistration};
use dispatchguard_core::runtime::{Runtime, RuntimeError};
use dispatchguard_core::state::{ExecutionState, TenantId, ToolId};

fn runtime(path: &Path) -> Runtime {
    let runtime = Runtime::open(path, "key-1".to_owned(), vec![7; 32], HashSet::new()).unwrap();
    runtime
        .register(ToolRegistration {
            contract: ToolContract::from_json(br#"{"id":"tool","name":"Tool","source_type":"PYTHON_CALLABLE","source_id":"tool","contract_version":"1","owner":"host","input_schema":true}"#).unwrap(),
            allowed_principals: HashSet::from(["alice".to_owned()]),
        })
        .unwrap();
    runtime
}

fn context() -> InvocationContext {
    InvocationContext {
        principal_id: "alice".to_owned(),
        agent_id: "agent".to_owned(),
        tenant_id: TenantId("tenant".to_owned()),
    }
}

#[test]
fn child_checkpoint() {
    let Ok(step) = std::env::var("DG_KILL_STEP") else {
        return;
    };
    let path = std::env::var("DG_JOURNAL_PATH").unwrap();
    let runtime = runtime(Path::new(&path));
    if step != "before" {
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
    for step in ["before", "after-dispatch", "after-final"] {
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
        let result = runtime.begin(
            &ToolId("tool".to_owned()),
            br#"{"x":2}"#,
            "scope",
            &context(),
        );
        if step == "after-dispatch" {
            assert!(matches!(result, Err(RuntimeError::UnresolvedPriorAction)));
        } else {
            assert!(result.is_ok());
        }
    }
}
