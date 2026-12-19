//! DE-1: the 13 built-in node types give identical outputs before and after
//! the node registry. `fixtures/node-outputs.json` was recorded by running this
//! same file against the pre-registry engine (main at 0560abd) with
//! `NODIN_RECORD_GOLDEN=<path> cargo test -p nodin-core --test golden_outputs`.
//! Without the variable, the current engine must reproduce it exactly.
use nodin_core::{Engine, Workflow};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const GOLDEN: &str = include_str!("fixtures/node-outputs.json");

fn workflow(id: &str, nodes: Value, connections: Value) -> Workflow {
    serde_json::from_value(json!({
        "schemaVersion": 1, "id": id, "name": id,
        "nodes": nodes, "connections": connections
    }))
    .unwrap()
}

/// Per-node status, output and error; timings and ids are left out.
fn summary(run: &Value) -> Value {
    let mut nodes = Map::new();
    for (id, node) in run["nodes"].as_object().unwrap() {
        nodes.insert(
            id.clone(),
            json!({"status": node["status"], "output": node["output"], "error": node["error"]}),
        );
    }
    json!({"status": run["status"], "nodes": nodes})
}

/// Serves one fixed JSON response and returns its origin.
async fn server() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 4096];
        while !bytes.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buffer).await.unwrap();
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..n]);
        }
        let body = r#"{"ok":true,"items":[1,2,3]}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
    });
    origin
}

#[tokio::test]
async fn built_in_nodes_match_pre_registry_outputs() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let mut results = Map::new();

    // Pure data and control nodes.
    let w = workflow(
        "data",
        json!([
            {"id":"start","type":"trigger.manual"},
            {"id":"same","type":"data.identity"},
            {"id":"set","type":"data.set","parameters":{"value":{"a":1,"b":[true,null,"x"],"from":"{{input.name}}"}}},
            {"id":"map","type":"data.map","parameters":{"items":[1,2,3],"template":{"n":"{{item}}","who":"{{input.name}}"}}},
            {"id":"yes","type":"logic.if","parameters":{"left":1,"equals":1}},
            {"id":"no","type":"logic.if","parameters":{"left":"{{input.name}}","equals":"other"}},
            {"id":"wait","type":"flow.delay","parameters":{"seconds":0}},
            {"id":"t","type":"data.set","parameters":{"value":"true branch"}},
            {"id":"f","type":"data.set","parameters":{"value":"false branch"}}
        ]),
        json!([
            {"from":"start","to":"same"},{"from":"same","to":"set"},{"from":"set","to":"map"},
            {"from":"map","to":"yes"},{"from":"map","to":"no"},
            {"from":"yes","to":"t","port":"true"},{"from":"no","to":"f","port":"true"},
            {"from":"t","to":"wait"}
        ]),
    );
    e.save(&w).unwrap();
    results.insert(
        "data".into(),
        summary(&e.run("data", json!({"name":"nodin"})).await.unwrap()),
    );

    // Failure.
    e.save(&workflow(
        "fail",
        json!([{"id":"boom","type":"flow.fail","parameters":{"message":"Stop here"}}]),
        json!([]),
    ))
    .unwrap();
    results.insert(
        "fail".into(),
        summary(&e.run("fail", Value::Null).await.unwrap()),
    );

    // Approval: waiting, then approved.
    e.save(&workflow(
        "approval",
        json!([
            {"id":"gate","type":"flow.approval"},
            {"id":"after","type":"data.set","parameters":{"value":"{{input}}"}}
        ]),
        json!([{"from":"gate","to":"after"}]),
    ))
    .unwrap();
    let waiting = e.run("approval", json!("approved input")).await.unwrap();
    results.insert("approval-waiting".into(), summary(&waiting));
    let done = e.approve(waiting["id"].as_str().unwrap()).await.unwrap();
    results.insert("approval-done".into(), summary(&done));

    // Files, through a folder grant.
    e.save(&workflow(
        "files",
        json!([
            {"id":"dir","type":"file.mkdir","parameters":{"path":"out"}},
            {"id":"create","type":"file.create","parameters":{"path":"out/note.txt","text":"hello {{input.name}}"}},
            {"id":"read","type":"file.read","parameters":{"path":"out/note.txt"}},
            {"id":"list","type":"file.list","parameters":{"path":"out"}}
        ]),
        json!([{"from":"dir","to":"create"},{"from":"create","to":"read"},{"from":"read","to":"list"}]),
    ))
    .unwrap();
    e.grant_folder("files", "default", folder.path(), true)
        .unwrap();
    results.insert(
        "files".into(),
        summary(&e.run("files", json!({"name":"nodin"})).await.unwrap()),
    );

    // HTTP, through an origin grant. The origin's port differs per run.
    let origin = server().await;
    e.save(&workflow(
        "http",
        json!([{"id":"get","type":"http.request","parameters":{"url":format!("{origin}/items"),"method":"GET"}}]),
        json!([]),
    ))
    .unwrap();
    e.grant_http("http", &origin, &["GET".into()]).unwrap();
    let http = summary(&e.run("http", Value::Null).await.unwrap());
    let http = serde_json::from_str(&http.to_string().replace(&origin, "ORIGIN")).unwrap();
    results.insert("http".into(), http);

    let actual = Value::Object(results);
    if let Ok(path) = std::env::var("NODIN_RECORD_GOLDEN") {
        std::fs::write(path, serde_json::to_string_pretty(&actual).unwrap() + "\n").unwrap();
        return;
    }
    let golden: Value = serde_json::from_str(GOLDEN).unwrap();
    // Every built-in type is exercised.
    let used: BTreeSet<String> = ["data", "fail", "approval", "files", "http"]
        .iter()
        .flat_map(|id| e.workflow(id).unwrap().nodes)
        .map(|n| n.kind)
        .collect();
    let built_in: BTreeSet<String> = [
        "trigger.manual",
        "data.identity",
        "data.set",
        "data.map",
        "logic.if",
        "flow.delay",
        "flow.fail",
        "flow.approval",
        "file.read",
        "file.create",
        "file.list",
        "file.mkdir",
        "http.request",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(used, built_in);
    for (case, expected) in golden.as_object().unwrap() {
        assert_eq!(
            &actual[case], expected,
            "case {case} differs from pre-registry output"
        );
    }
    assert_eq!(actual, golden);
}
