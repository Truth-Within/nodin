use nodin_core::{validate, Engine, Workflow};
use serde_json::{json, Value};
fn wf(nodes: Value, edges: Value) -> Workflow {
    serde_json::from_value(
        json!({"schemaVersion":1,"id":"test","name":"Test","nodes":nodes,"connections":edges}),
    )
    .unwrap()
}
fn setup() -> (tempfile::TempDir, Engine) {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::open(dir.path()).unwrap();
    (dir, e)
}
#[tokio::test]
async fn persisted_order_and_expressions() {
    let (dir, e) = setup();
    e.save(&wf(
        json!([
 {"id":"a","type":"data.set","parameters":{"value":{"x":42}}},
 {"id":"b","type":"data.set","parameters":{"value":"{{input.x}}"}}]),
        json!([{"from":"a","to":"b"}]),
    ))
    .unwrap();
    let r = e.run("test", Value::Null).await.unwrap();
    assert_eq!(r["status"], "succeeded");
    assert_eq!(r["nodes"]["b"]["output"], 42);
    let reopened = Engine::open(dir.path()).unwrap();
    assert_eq!(reopened.list().unwrap().len(), 1);
    assert_eq!(reopened.runs().unwrap()[0]["id"], r["id"]);
}
#[test]
fn rejects_cycle_unknown_node_and_invalid_ports() {
    let (_dir, e) = setup();
    assert!(e
        .save(&wf(json!([{"id":"a","type":"process.exec"}]), json!([])))
        .is_err());
    assert!(validate(&wf(
        json!([{"id":"a","type":"data.identity"}]),
        json!([{"from":"a","to":"a"}])
    ))
    .is_err());
    assert!(validate(&wf(
        json!([{"id":"a","type":"data.identity"},{"id":"b","type":"data.identity"}]),
        json!([{"from":"a","to":"b","port":"true"}])
    ))
    .is_err());
}
#[tokio::test]
async fn branching_skips_failure() {
    let (_dir, e) = setup();
    e.save(&wf(json!([{"id":"a","type":"logic.if","parameters":{"left":1,"equals":1}},{"id":"yes","type":"data.set","parameters":{"value":"yes"}},{"id":"no","type":"flow.fail"}]),json!([{"from":"a","to":"yes","port":"true"},{"from":"a","to":"no","port":"false"}]))).unwrap();
    let r = e.run("test", Value::Null).await.unwrap();
    assert_eq!(r["status"], "succeeded");
    assert_eq!(r["nodes"]["no"]["status"], "skipped");
}
#[tokio::test]
async fn map_template_and_retry() {
    let (_dir, e) = setup();
    e.save(&wf(json!([{"id":"a","type":"data.map","parameters":{"items":[{"x":1},{"x":2}],"template":{"n":"{{item.x}}"}}}]),json!([]))).unwrap();
    assert_eq!(
        e.run("test", Value::Null).await.unwrap()["nodes"]["a"]["output"],
        json!([{"n":1},{"n":2}])
    );
    e.save(&wf(
        json!([{"id":"a","type":"flow.fail","retry":{"attempts":3,"backoff":0.001}}]),
        json!([]),
    ))
    .unwrap();
    let r = e.run("test", Value::Null).await.unwrap();
    assert_eq!(r["status"], "failed");
    assert_eq!(r["nodes"]["a"]["attempts"], 3);
}
#[tokio::test]
async fn timeout_and_approval() {
    let (_dir, e) = setup();
    let mut w = wf(
        json!([{"id":"a","type":"flow.delay","parameters":{"seconds":20}}]),
        json!([]),
    );
    w.settings = json!({"timeout":0.02});
    e.save(&w).unwrap();
    assert_eq!(
        e.run("test", Value::Null).await.unwrap()["status"],
        "timed_out"
    );
    e.save(&wf(json!([{"id":"a","type":"flow.approval"}]), json!([])))
        .unwrap();
    assert_eq!(
        e.run("test", Value::Null).await.unwrap()["status"],
        "waiting_approval"
    );
}
#[tokio::test]
async fn background_schedule_and_single_instance() {
    let (_dir, e) = setup();
    e.save(&wf(json!([{"id":"a","type":"data.identity"}]), json!([])))
        .unwrap();
    e.schedule("test", 1.0).unwrap();
    let worker = e.clone();
    let task = tokio::spawn(async move { worker.serve().await });
    tokio::time::sleep(std::time::Duration::from_millis(1250)).await;
    assert!(!e.runs().unwrap().is_empty());
    assert!(e.lock_service().is_err());
    task.abort();
}

#[tokio::test]
async fn approval_uses_snapshot_and_does_not_repeat_completed_nodes() {
    let (_dir, e) = setup();
    let original = wf(
        json!([
            {"id":"start","type":"data.identity"},
            {"id":"approval","type":"flow.approval"},
            {"id":"end","type":"data.set","parameters":{"value":"{{input}}"}}
        ]),
        json!([{"from":"start","to":"approval"},{"from":"approval","to":"end"}]),
    );
    e.save(&original).unwrap();
    let paused = e
        .run("test", json!({"keep":"original input"}))
        .await
        .unwrap();
    assert_eq!(paused["status"], "waiting_approval");
    // A subsequent edit must not change the execution that the user approves.
    e.save(&wf(
        json!([{"id":"replacement","type":"flow.fail"}]),
        json!([]),
    ))
    .unwrap();
    let id = paused["id"].as_str().unwrap();
    let resumed = e.approve(id).await.unwrap();
    assert_eq!(resumed["status"], "succeeded");
    assert_eq!(
        resumed["nodes"]["end"]["output"],
        json!({"keep":"original input"})
    );
    assert_eq!(paused["nodes"]["start"], resumed["nodes"]["start"]);
    assert_eq!(resumed["approvals"].as_array().unwrap().len(), 1);
    assert!(e.approve(id).await.is_err());
}

#[tokio::test]
async fn approval_claim_is_atomic_between_clients() {
    let (dir, e) = setup();
    e.save(&wf(json!([{"id":"approve","type":"flow.approval"},{"id":"wait","type":"flow.delay","parameters":{"seconds":0.1}}]),json!([{"from":"approve","to":"wait"}]))).unwrap();
    let paused = e.run("test", Value::Null).await.unwrap();
    let other = Engine::open(dir.path()).unwrap();
    let id = paused["id"].as_str().unwrap();
    let (first, second) = tokio::join!(e.approve(id), other.approve(id));
    assert!(first.is_ok() ^ second.is_ok());
    assert_eq!(
        e.run_record(id).unwrap()["approvals"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn stop_service_releases_lock_and_unschedule_removes_trigger() {
    let (_dir, e) = setup();
    e.save(&wf(json!([{"id":"a","type":"data.identity"}]), json!([])))
        .unwrap();
    e.schedule("test", 1.0).unwrap();
    assert_eq!(e.unschedule("test").unwrap()["removed"], true);
    assert_eq!(e.unschedule("test").unwrap()["removed"], false);
    let worker = e.clone();
    let task = tokio::spawn(async move { worker.serve().await });
    for _ in 0..50 {
        if e.lock_service().is_err() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(e.stop_service().unwrap()["status"], "stop_requested");
    tokio::time::timeout(std::time::Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(e.lock_service().is_ok());
    assert_eq!(e.stop_service().unwrap()["status"], "not_running");
    assert!(e.runs().unwrap().is_empty());
}

#[test]
fn preserves_workflow_and_node_metadata() {
    let (_dir, e) = setup();
    let w:Workflow=serde_json::from_value(json!({"schemaVersion":1,"id":"test","name":"Preserve","description":"Original description","metadata":{"owner":"local"},"settings":{"timeout":30},"nodes":[{"id":"a","type":"data.identity","annotation":"keep me","retry":{"attempts":3,"backoff":0.1}}]})).unwrap();
    e.save(&w).unwrap();
    let exported = serde_json::to_value(e.workflow("test").unwrap()).unwrap();
    assert_eq!(exported["metadata"]["owner"], "local");
    assert_eq!(exported["description"], "Original description");
    assert_eq!(exported["nodes"][0]["annotation"], "keep me");
    assert_eq!(exported["nodes"][0]["retry"]["attempts"], 3);
}
