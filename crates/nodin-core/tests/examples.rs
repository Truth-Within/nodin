//! The shipped examples produce identical results across engine changes.
//! `fixtures/example-outputs.json` was recorded with the engine before
//! Milestone D (commit 958ed3e) by running this test with
//! NODIN_RECORD_EXAMPLES=1. rust-http needs a service on 127.0.0.1:8080 and
//! is covered by tests/http.rs instead.
use nodin_core::{Engine, Plugin, Workflow};
use serde_json::{json, Map, Value};
use std::path::Path;

fn example(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Node statuses and outputs, without timings, ids or attempt counts.
fn outcome(run: &Value) -> Value {
    let mut nodes = Map::new();
    for (id, n) in run["nodes"].as_object().unwrap() {
        nodes.insert(
            id.clone(),
            json!({"status": n["status"], "output": n["output"]}),
        );
    }
    json!({"status": run["status"], "nodes": nodes})
}

#[tokio::test]
async fn shipped_examples_produce_identical_results() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let plugin: Plugin = serde_json::from_value(example("hello-plugin.json")).unwrap();
    e.install_unsigned_plugin(&plugin, false).unwrap();
    let mut results = Map::new();
    for (file, input) in [
        ("hello.json", json!(null)),
        ("rust-hello.json", json!({"name": "nodin"})),
        ("rust-files.json", json!({"path": "nodin-report.txt"})),
        ("rust-plugin.json", json!(null)),
    ] {
        let w: Workflow = serde_json::from_value(example(file)).unwrap();
        e.save(&w).unwrap();
        if file == "rust-files.json" {
            e.grant_files(&w.id, folder.path(), true).unwrap();
        }
        let run = e.run(&w.id, input).await.unwrap();
        results.insert(file.to_owned(), outcome(&run));
    }
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/example-outputs.json");
    let results = Value::Object(results);
    if std::env::var_os("NODIN_RECORD_EXAMPLES").is_some() {
        std::fs::write(
            &fixture,
            serde_json::to_string_pretty(&results).unwrap() + "\n",
        )
        .unwrap();
    }
    let expected: Value =
        serde_json::from_str(&std::fs::read_to_string(&fixture).unwrap()).unwrap();
    assert_eq!(results, expected);
}
