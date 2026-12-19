//! The portable workflow format (ADR-017): no secrets, grants, paths or
//! history; credential references only; versioned envelope.
use nodin_core::{portable, Engine, Workflow};
use serde_json::{json, Value};

fn sample() -> Workflow {
    serde_json::from_value(json!({"schemaVersion":1,"id":"share","name":"Share me","nodes":[
        {"id":"read","type":"file.read","parameters":{"folder":"inbox","path":"a.txt"}},
        {"id":"call","type":"http.request","parameters":{"url":"https://api.example.com/x","credential":"team-api"}},
        {"id":"call2","type":"http.request@1","parameters":{"url":"https://api.example.com/y","credential":"team-api"}},
        {"id":"set","type":"data.set","parameters":{"value":1}}
    ]}))
    .unwrap()
}

#[test]
fn export_contains_no_grants_paths_or_history() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let marker = folder.path().join("very-private-folder-marker");
    std::fs::create_dir(&marker).unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&sample()).unwrap();
    e.grant_folder("share", "inbox", &marker, false).unwrap();
    e.grant_http("share", "https://api.example.com", &["GET".into()])
        .unwrap();
    let exported = e.export_workflow("share").unwrap();
    assert_eq!(exported["format"], portable::FORMAT);
    assert_eq!(exported["formatVersion"], 1);
    assert_eq!(
        exported["requires"]["nodeTypes"],
        json!(["data.set@1", "file.read@1", "http.request@1"])
    );
    assert_eq!(
        exported["credentials"],
        json!([{"alias":"team-api","type":"bearer","usedBy":["call","call2"]}])
    );
    let text = exported.to_string();
    for forbidden in [
        "very-private-folder-marker",
        "fingerprint",
        "grant",
        "\"runs\"",
        "secret",
    ] {
        assert!(
            !text.contains(forbidden),
            "export leaks {forbidden}: {text}"
        );
    }
}

#[test]
fn import_round_trips_reports_missing_credentials_and_grants_nothing() {
    let source = tempfile::tempdir().unwrap();
    let a = Engine::open(source.path()).unwrap();
    a.save(&sample()).unwrap();
    let exported = a.export_workflow("share").unwrap();

    let target = tempfile::tempdir().unwrap();
    let b = Engine::open(target.path()).unwrap();
    let imported = b.import_workflow(&exported).unwrap();
    assert_eq!(imported["id"], "share");
    assert_eq!(
        imported["credentials"],
        json!([{"alias":"team-api","mapped":null,"missing":true}])
    );
    assert!(b.grants(Some("share")).unwrap().is_empty());
    assert_eq!(
        serde_json::to_value(b.workflow("share").unwrap()).unwrap(),
        serde_json::to_value(a.workflow("share").unwrap()).unwrap()
    );
    // Bare workflow JSON (the format before envelopes) is still accepted.
    let bare = serde_json::to_value(sample()).unwrap();
    assert_eq!(b.import_workflow(&bare).unwrap()["version"], 2);
}

#[test]
fn newer_or_foreign_formats_and_missing_plugins_are_refused() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let mut env = json!({"format":"nodin-workflow","formatVersion":2,"workflow":sample()});
    assert!(e
        .import_workflow(&env)
        .unwrap_err()
        .to_string()
        .contains("newer"));
    env["format"] = json!("other");
    assert!(e.import_workflow(&env).is_err());
    let with_plugin = json!({"format":"nodin-workflow","formatVersion":1,"workflow":{
        "schemaVersion":1,"id":"p","name":"P","nodes":[{"id":"n","type":"plugin.absent"}]}});
    assert!(e
        .import_workflow(&with_plugin)
        .unwrap_err()
        .to_string()
        .contains("absent"));
    assert!(e.list().unwrap().is_empty());
    let _: Value = e.export_workflow("missing").unwrap_err().to_string().into();
}
