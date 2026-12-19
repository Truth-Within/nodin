//! Workflow deletion: transactional cleanup, refusal cases and retained history.
use nodin_core::{now, Engine, Workflow};
use serde_json::{json, Value};

fn workflow(id: &str, nodes: Value) -> Workflow {
    serde_json::from_value(json!({"schemaVersion":1,"id":id,"name":id,"nodes":nodes})).unwrap()
}
fn count(root: &std::path::Path, sql: &str, id: &str) -> i64 {
    rusqlite::Connection::open(root.join("nodin-rust.sqlite"))
        .unwrap()
        .query_row(sql, [id], |r| r.get(0))
        .unwrap()
}
/// Workflow with two versions, a schedule, folder/HTTP/credential grants and a run.
async fn fully_configured(root: &std::path::Path, engine: &Engine) -> Value {
    engine
        .save(&workflow(
            "doomed",
            json!([{"id":"a","type":"data.set","parameters":{"value":1}}]),
        ))
        .unwrap();
    engine
        .save(&workflow(
            "doomed",
            json!([{"id":"a","type":"data.set","parameters":{"value":2}}]),
        ))
        .unwrap();
    engine.schedule("doomed", 3600.0).unwrap();
    let folder = tempfile::tempdir().unwrap();
    engine.grant_files("doomed", folder.path(), false).unwrap();
    engine
        .grant_http("doomed", "https://example.invalid", &["GET".into()])
        .unwrap();
    // Credential metadata only; no OS secret store is involved in this test.
    rusqlite::Connection::open(root.join("nodin-rust.sqlite"))
        .unwrap()
        .execute("INSERT INTO credentials VALUES('api','test-store-key')", [])
        .unwrap();
    engine.grant_credential("doomed", "api").unwrap();
    engine.run("doomed", Value::Null).await.unwrap()
}

#[tokio::test]
async fn delete_removes_definition_versions_schedule_and_grants_but_keeps_history() {
    let root = tempfile::tempdir().unwrap();
    let engine = Engine::open(root.path()).unwrap();
    let run = fully_configured(root.path(), &engine).await;
    engine
        .save(&workflow(
            "other",
            json!([{"id":"x","type":"data.identity"}]),
        ))
        .unwrap();
    engine.grant_credential("other", "api").unwrap();

    let result = engine.delete_workflow("doomed").unwrap();
    assert_eq!(result["deleted"], true);
    assert_eq!(result["versionsRemoved"], 2);
    assert_eq!(result["scheduleRemoved"], true);
    assert_eq!(
        result["grantsRevoked"],
        json!({"files":1,"http":1,"credentials":1})
    );
    assert_eq!(result["runsRetained"], 1);

    let p = root.path();
    assert!(engine.workflow("doomed").is_err());
    assert_eq!(
        count(p, "SELECT COUNT(*) FROM versions WHERE id=?", "doomed"),
        0
    );
    assert_eq!(
        count(
            p,
            "SELECT COUNT(*) FROM wakeups WHERE kind='schedule' AND workflow_id=?",
            "doomed"
        ),
        0
    );
    // Capability grants of every family are gone (schema 7 stores them in `grants`).
    assert_eq!(
        count(
            p,
            "SELECT COUNT(*) FROM grants WHERE workflow_id=?",
            "doomed"
        ),
        0
    );
    // The deletion is recorded in the append-only audit log.
    let events = engine.audit_events(Some("doomed"), 50).unwrap();
    assert_eq!(events[0]["action"], "workflow.deleted");
    assert_eq!(events[0]["detail"]["grantsRevoked"], 3);
    // Unrelated workflows, grants and the credential itself are untouched.
    assert_eq!(engine.list().unwrap().len(), 1);
    assert_eq!(engine.credential_grants().unwrap().len(), 1);
    assert_eq!(
        count(p, "SELECT COUNT(*) FROM credentials WHERE id=?", "api"),
        1
    );
    // History stays inspectable with its immutable snapshot.
    let kept = engine.run_record(run["id"].as_str().unwrap()).unwrap();
    assert_eq!(kept["status"], "succeeded");
    assert_eq!(kept["workflow"]["nodes"][0]["parameters"]["value"], 2);
    // A new workflow with the same id starts a fresh history and gets no grants.
    let saved = engine
        .save(&workflow(
            "doomed",
            json!([{"id":"a","type":"data.identity"}]),
        ))
        .unwrap();
    assert_eq!(saved["version"], 1);
    assert!(engine.file_grants().unwrap().is_empty());
    assert!(engine.http_grants().unwrap().is_empty());
}

#[test]
fn deleting_an_unknown_workflow_fails_and_changes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let engine = Engine::open(root.path()).unwrap();
    engine
        .save(&workflow(
            "kept",
            json!([{"id":"a","type":"data.identity"}]),
        ))
        .unwrap();
    let error = engine.delete_workflow("missing").unwrap_err().to_string();
    assert!(error.contains("not found"), "{error}");
    assert_eq!(engine.list().unwrap().len(), 1);
}

#[tokio::test]
async fn failed_deletion_rolls_back_every_change() {
    let root = tempfile::tempdir().unwrap();
    let engine = Engine::open(root.path()).unwrap();
    fully_configured(root.path(), &engine).await;
    let p = root.path();
    // Force the final statement of the transaction to fail.
    rusqlite::Connection::open(p.join("nodin-rust.sqlite"))
        .unwrap()
        .execute_batch("CREATE TRIGGER block_delete BEFORE DELETE ON workflows BEGIN SELECT RAISE(ABORT,'forced failure'); END;")
        .unwrap();
    let error = engine.delete_workflow("doomed").unwrap_err().to_string();
    assert!(error.contains("forced failure"), "{error}");
    assert!(engine.workflow("doomed").is_ok());
    assert_eq!(
        count(p, "SELECT COUNT(*) FROM versions WHERE id=?", "doomed"),
        2
    );
    assert_eq!(
        count(
            p,
            "SELECT COUNT(*) FROM wakeups WHERE kind='schedule' AND workflow_id=?",
            "doomed"
        ),
        1
    );
    assert_eq!(engine.file_grants().unwrap().len(), 1);
    assert_eq!(engine.http_grants().unwrap().len(), 1);
    assert_eq!(engine.credential_grants().unwrap().len(), 1);
    // Once the fault is gone the same deletion succeeds.
    rusqlite::Connection::open(p.join("nodin-rust.sqlite"))
        .unwrap()
        .execute_batch("DROP TRIGGER block_delete;")
        .unwrap();
    assert_eq!(engine.delete_workflow("doomed").unwrap()["deleted"], true);
}

#[tokio::test]
async fn waiting_approval_blocks_deletion_until_cancelled() {
    let root = tempfile::tempdir().unwrap();
    let engine = Engine::open(root.path()).unwrap();
    engine
        .save(&workflow(
            "approval",
            json!([{"id":"gate","type":"flow.approval"}]),
        ))
        .unwrap();
    let run = engine.run("approval", Value::Null).await.unwrap();
    assert_eq!(run["status"], "waiting_approval");
    let error = engine.delete_workflow("approval").unwrap_err().to_string();
    assert!(error.contains("waiting for approval"), "{error}");
    assert!(engine.workflow("approval").is_ok());
    engine.cancel(run["id"].as_str().unwrap()).unwrap();
    assert_eq!(
        engine.delete_workflow("approval").unwrap()["runsRetained"],
        1
    );
}

#[tokio::test]
async fn live_execution_blocks_deletion_but_interrupted_runs_do_not() {
    let root = tempfile::tempdir().unwrap();
    let engine = Engine::open(root.path()).unwrap();
    engine
        .save(&workflow(
            "slow",
            json!([{"id":"wait","type":"flow.delay","parameters":{"seconds":30}}]),
        ))
        .unwrap();
    let running = engine.clone();
    let task = tokio::spawn(async move { running.run("slow", Value::Null).await.unwrap() });
    let mut run_id = None;
    for _ in 0..200 {
        if let Some(r) = engine.runs().unwrap().first() {
            run_id = Some(r["id"].as_str().unwrap().to_owned());
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let run_id = run_id.expect("run started");
    // Another client (separate connection) sees the live lease.
    let other = Engine::open(root.path()).unwrap();
    let error = other.delete_workflow("slow").unwrap_err().to_string();
    assert!(error.contains("running now"), "{error}");
    other.cancel(&run_id).unwrap();
    assert_eq!(task.await.unwrap()["status"], "cancelled");

    // A run left "running" by a crashed process holds no lease.
    let interrupted = uuid_like();
    rusqlite::Connection::open(root.path().join("nodin-rust.sqlite"))
        .unwrap()
        .execute(
            "INSERT INTO runs(id,workflow_id,status,body,created) VALUES(?,?,'running',?,?)",
            rusqlite::params![
                interrupted,
                "slow",
                json!({"id":interrupted,"workflow_id":"slow","status":"running","nodes":{}})
                    .to_string(),
                now()
            ],
        )
        .unwrap();
    let result = other.delete_workflow("slow").unwrap();
    assert_eq!(result["runsRetained"], 2);
    assert_eq!(other.run_record(&interrupted).unwrap()["status"], "running");
}

fn uuid_like() -> String {
    // Fixed, valid UUID text; run locks require UUID identifiers.
    "6f1c2b9e-3a4d-4e5f-8a7b-9c0d1e2f3a4b".into()
}

#[tokio::test]
async fn retained_run_of_deleted_workflow_resumes_from_snapshot_without_old_grants() {
    let root = tempfile::tempdir().unwrap();
    let engine = Engine::open(root.path()).unwrap();
    engine
        .save(&workflow(
            "reader",
            json!([{"id":"read","type":"file.read","parameters":{"path":"x.txt"}}]),
        ))
        .unwrap();
    let failed = engine.run("reader", Value::Null).await.unwrap();
    assert_eq!(failed["status"], "failed");
    engine.delete_workflow("reader").unwrap();
    assert!(engine.workflow("reader").is_err());

    // The snapshot is still resumable, but no folder grant exists any more.
    let resumed = engine
        .resume(failed["id"].as_str().unwrap(), true)
        .await
        .unwrap();
    assert_eq!(resumed["status"], "failed");
    assert_eq!(resumed["recoveries"].as_array().unwrap().len(), 1);
    assert_eq!(resumed["workflow"]["id"], "reader");
}
