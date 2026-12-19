use nodin_core::{Engine, Workflow};
use serde_json::json;
#[tokio::test]
async fn reviewed_recovery_preserves_completed_effects_and_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let engine = Engine::open(root.path()).unwrap();
    let w:Workflow=serde_json::from_value(json!({"schemaVersion":1,"id":"recover","name":"Recover","nodes":[{"id":"create","type":"file.create","parameters":{"path":"once.txt","text":"only once"}},{"id":"read","type":"file.read","parameters":{"path":"later.txt"}}],"connections":[{"from":"create","to":"read"}]})).unwrap();
    engine.save(&w).unwrap();
    engine.grant_files("recover", files.path(), true).unwrap();
    let failed = engine.run("recover", json!(null)).await.unwrap();
    assert_eq!(failed["status"], "failed");
    let id = failed["id"].as_str().unwrap();
    assert!(engine.resume(id, false).await.is_err());
    std::fs::write(files.path().join("later.txt"), "available now").unwrap();
    let mut edited = w.clone();
    edited.nodes[0].parameters = json!({"path":"different.txt","text":"must not run"});
    engine.save(&edited).unwrap();
    let result = engine.resume(id, true).await.unwrap();
    assert_eq!(result["status"], "succeeded");
    assert_eq!(result["nodes"]["create"], failed["nodes"]["create"]);
    assert_eq!(result["recoveries"][0]["previousStatus"], "failed");
    assert_eq!(
        std::fs::read_to_string(files.path().join("once.txt")).unwrap(),
        "only once"
    );
    assert!(!files.path().join("different.txt").exists());
    assert!(engine.resume(id, true).await.is_err());
}
#[tokio::test]
async fn active_and_cancelled_runs_cannot_be_recovered() {
    let root = tempfile::tempdir().unwrap();
    let engine = Engine::open(root.path()).unwrap();
    let w:Workflow=serde_json::from_value(json!({"schemaVersion":1,"id":"active","name":"Active","nodes":[{"id":"delay","type":"flow.delay","parameters":{"seconds":30}}]})).unwrap();
    engine.save(&w).unwrap();
    let running = engine.clone();
    let task = tokio::spawn(async move { running.run("active", json!(null)).await.unwrap() });
    let mut run = None;
    for _ in 0..100 {
        if let Some(r) = engine.runs().unwrap().first() {
            run = Some(r.clone());
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let run = run.unwrap();
    let id = run["id"].as_str().unwrap();
    let other = Engine::open(root.path()).unwrap();
    assert!(other
        .resume(id, true)
        .await
        .unwrap_err()
        .to_string()
        .contains("active"));
    other.cancel(id).unwrap();
    assert_eq!(task.await.unwrap()["status"], "cancelled");
    assert!(other.resume(id, true).await.is_err());
}
