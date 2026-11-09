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
