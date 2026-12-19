use nodin_core::{Engine, Plugin, Workflow};
use serde_json::{json, Value};
fn plugin(value: i32) -> Plugin {
    serde_json::from_value(json!({"schemaVersion":1,"id":"answer","name":"Answer","version":"1.0.0","base":"data.set","parameters":{"value":value},"permissions":[]})).unwrap()
}
fn workflow() -> Workflow {
    serde_json::from_value(json!({"schemaVersion":1,"id":"plugins","name":"Plugins","nodes":[{"id":"approval","type":"flow.approval"},{"id":"answer","type":"plugin.answer"}],"connections":[{"from":"approval","to":"answer"}]})).unwrap()
}
#[tokio::test]
async fn plugin_lifecycle_and_approval_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::open(dir.path()).unwrap();
    assert!(e.save(&workflow()).is_err());
    e.install_unsigned_plugin(&plugin(42), false).unwrap();
    assert!(e.install_unsigned_plugin(&plugin(99), false).is_err());
    e.save(&workflow()).unwrap();
    let waiting = e.run("plugins", Value::Null).await.unwrap();
    assert_eq!(waiting["status"], "waiting_approval");
    e.install_unsigned_plugin(&plugin(99), true).unwrap();
    let resumed = e.approve(waiting["id"].as_str().unwrap()).await.unwrap();
    assert_eq!(resumed["nodes"]["answer"]["output"], 42);
    assert_eq!(
        resumed["workflow"]["nodes"][1]["resolvedPlugin"]["id"],
        "answer"
    );
    assert_eq!(
        e.workflow("plugins").unwrap().nodes[1].kind,
        "plugin.answer"
    );
    let second = e.run("plugins", Value::Null).await.unwrap();
    assert!(e.remove_plugin("answer").unwrap()["removed"]
        .as_bool()
        .unwrap());
    assert!(e.run("plugins", Value::Null).await.is_err());
    let resumed = e.approve(second["id"].as_str().unwrap()).await.unwrap();
    assert_eq!(resumed["nodes"]["answer"]["output"], 99);
    assert!(Engine::open(dir.path())
        .unwrap()
        .plugins()
        .unwrap()
        .is_empty());
}
#[test]
fn rejects_privileged_recursive_and_malformed_plugins() {
    for base in [
        "process.exec",
        "flow.approval",
        "plugin.answer",
        "file.read",
    ] {
        let mut p = plugin(42);
        p.base = base.into();
        assert!(p.validate().is_err());
    }
    let mut p = plugin(42);
    p.permissions.push("filesystem".into());
    assert!(p.validate().is_err());
    for id in ["../escape", "", "data.set", "bad/id"] {
        let mut p = plugin(42);
        p.id = id.into();
        assert!(p.validate().is_err());
    }
    let mut value = serde_json::to_value(plugin(42)).unwrap();
    value["command"] = json!("anything");
    assert!(serde_json::from_value::<Plugin>(value).is_err());
}
#[tokio::test]
async fn parameters_override_defaults_and_catalog_persists() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::open(dir.path()).unwrap();
    e.install_unsigned_plugin(&plugin(42), false).unwrap();
    let reopened = Engine::open(dir.path()).unwrap();
    assert!(reopened
        .integrations()
        .unwrap()
        .contains(&"plugin.answer".to_string()));
    let w: Workflow = serde_json::from_value(json!({"schemaVersion":1,"id":"override","name":"Override","nodes":[{"id":"n","type":"plugin.answer","parameters":{"value":"{{input.x}}"}}]})).unwrap();
    reopened.save(&w).unwrap();
    let run = reopened.run("override", json!({"x":7})).await.unwrap();
    assert_eq!(run["nodes"]["n"]["output"], 7);
}
