use nodin_core::{Engine, Workflow};
use serde_json::{json, Value};
#[tokio::test]
async fn running_delay_can_be_cancelled_from_another_client() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::open(dir.path()).unwrap();
    let other = Engine::open(dir.path()).unwrap();
    let workflow: Workflow = serde_json::from_value(json!({"schemaVersion":1,"id":"cancel","name":"Cancel","nodes":[{"id":"delay","type":"flow.delay","parameters":{"seconds":30}},{"id":"after","type":"data.set","parameters":{"value":42}}],"connections":[{"from":"delay","to":"after"}]})).unwrap();
    engine.save(&workflow).unwrap();
    let task = tokio::spawn(async move { engine.run("cancel", Value::Null).await.unwrap() });
    let mut id = None;
    for _ in 0..100 {
        if let Some(run) = other.runs().unwrap().first() {
            id = Some(run["id"].as_str().unwrap().to_owned());
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let id = id.expect("run must become visible");
    other.cancel(&id).unwrap();
    let result = tokio::time::timeout(std::time::Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result["status"], "cancelled");
    assert_eq!(result["nodes"]["delay"]["status"], "cancelled");
    assert!(result["nodes"]["after"].is_null());
    assert_eq!(other.run_record(&id).unwrap()["status"], "cancelled");
    assert!(other.cancel(&id).is_err());
}
#[tokio::test]
async fn cancelling_approval_prevents_resume() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::open(dir.path()).unwrap();
    let workflow: Workflow = serde_json::from_value(json!({"schemaVersion":1,"id":"approval","name":"Approval","nodes":[{"id":"gate","type":"flow.approval"}]})).unwrap();
    engine.save(&workflow).unwrap();
    let waiting = engine.run("approval", Value::Null).await.unwrap();
    let id = waiting["id"].as_str().unwrap();
    engine.cancel(id).unwrap();
    assert_eq!(engine.run_record(id).unwrap()["status"], "cancelled");
    assert!(engine.approve(id).await.is_err());
}
