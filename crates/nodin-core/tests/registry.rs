//! The node registry (ADR-001): descriptors, versioned types, parameter
//! schemas, run pins and grant fingerprints derived from declarations.
use nodin_core::{registry, Engine, Workflow};
use serde_json::{json, Value};

fn workflow(nodes: Value) -> Workflow {
    serde_json::from_value(json!({"schemaVersion":1,"id":"w","name":"W","nodes":nodes})).unwrap()
}

#[test]
fn registry_serves_every_built_in_type_once() {
    let kinds: Vec<_> = registry::descriptors().map(|d| d.type_id()).collect();
    assert_eq!(
        kinds,
        [
            "trigger.manual@1",
            "data.identity@1",
            "data.set@1",
            "data.map@1",
            "logic.if@1",
            "flow.delay@1",
            "flow.fail@1",
            "flow.approval@1",
            "file.read@1",
            "file.create@1",
            "file.list@1",
            "file.mkdir@1",
            "http.request@1",
            // Milestone D control-flow types, appended so existing order is unchanged.
            "logic.if@2",
            "logic.switch@1",
            "flow.merge@1",
            "flow.loop@1",
            "flow.subworkflow@1",
            "flow.wait@1",
            "data.setVariable@1",
        ]
    );
    for d in registry::descriptors() {
        let described = d.describe();
        assert_eq!(described["parameters"]["type"], "object", "{}", d.kind);
        assert!(!d.ports.is_empty());
    }
    assert_eq!(nodin_core::types().len(), 20);
}

#[test]
fn unversioned_types_resolve_to_version_one() {
    assert_eq!(
        registry::resolve("data.set").unwrap().type_id(),
        "data.set@1"
    );
    assert_eq!(
        registry::resolve("data.set@1").unwrap().type_id(),
        "data.set@1"
    );
    assert!(registry::resolve("data.set@2").is_err());
    assert!(registry::resolve("data.set@0").is_err());
    assert!(registry::resolve("data.set@x").is_err());
    assert!(registry::resolve("shell.exec").is_err());
}

#[tokio::test]
async fn versioned_types_execute_and_runs_pin_type_versions() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let mut w = workflow(json!([
        {"id":"a","type":"data.set@1","parameters":{"value":7}},
        {"id":"b","type":"logic.if","parameters":{"left":"{{input}}","equals":7}}
    ]));
    w.connections = serde_json::from_value(json!([{"from":"a","to":"b"}])).unwrap();
    e.save(&w).unwrap();
    let run = e.run("w", json!(7)).await.unwrap();
    assert_eq!(run["status"], "succeeded");
    assert_eq!(run["nodes"]["a"]["output"], 7);
    assert_eq!(run["nodes"]["b"]["output"]["condition"], true);
    assert_eq!(run["nodeTypes"], json!({"a":"data.set@1","b":"logic.if@1"}));
    // Workflows without settings.expressionLanguage keep the legacy language 1.
    assert_eq!(run["expressionLanguage"], 1);
    assert_eq!(
        e.run_record(run["id"].as_str().unwrap()).unwrap()["nodeTypes"],
        run["nodeTypes"]
    );

    w.nodes[0].kind = "data.set@9".into();
    assert!(e
        .save(&w)
        .unwrap_err()
        .to_string()
        .contains("Unsupported node"));
}

#[tokio::test]
async fn runs_recorded_before_the_registry_resume_as_version_one() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let w = workflow(json!([
        {"id":"gate","type":"flow.approval"},
        {"id":"after","type":"data.set","parameters":{"value":"done"}}
    ]));
    let mut w = w;
    w.connections = serde_json::from_value(json!([{"from":"gate","to":"after"}])).unwrap();
    e.save(&w).unwrap();
    let waiting = e.run("w", Value::Null).await.unwrap();
    assert_eq!(waiting["status"], "waiting_approval");
    // Simulate a record written by an older release: no pins.
    let id = waiting["id"].as_str().unwrap();
    let db = rusqlite::Connection::open(state.path().join("nodin-rust.sqlite")).unwrap();
    let mut record = e.run_record(id).unwrap();
    record.as_object_mut().unwrap().remove("nodeTypes");
    db.execute(
        "UPDATE runs SET body=?, format=1 WHERE id=?",
        rusqlite::params![record.to_string(), id],
    )
    .unwrap();
    let done = e.approve(id).await.unwrap();
    assert_eq!(done["status"], "succeeded");
    assert_eq!(done["nodes"]["after"]["output"], "done");
}

#[test]
fn parameters_are_checked_against_descriptor_schemas() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let bad = [
        json!({"id":"d","type":"flow.delay","parameters":{"seconds":"soon"}}),
        json!({"id":"d","type":"flow.delay","parameters":{"seconds":90000}}),
        json!({"id":"r","type":"file.read","parameters":{"path":5}}),
        json!({"id":"r","type":"file.read","parameters":{"folder":"","path":"a"}}),
        json!({"id":"h","type":"http.request","parameters":{"url":"https://x.test","timeout":0}}),
        json!({"id":"m","type":"data.map","parameters":{"items":"not a list"}}),
    ];
    for node in bad {
        let err = e
            .save(&workflow(json!([node.clone()])))
            .unwrap_err()
            .to_string();
        assert!(err.contains("Invalid parameters"), "{node}: {err}");
    }
    // Expressions are accepted anywhere and checked at run time.
    e.save(&workflow(json!([
        {"id":"d","type":"flow.delay","parameters":{"seconds":"{{input.wait}}"}},
        {"id":"m","type":"data.map","parameters":{"items":"{{input.list}}","template":"{{item}}"}}
    ])))
    .unwrap();
}

#[test]
fn schema_checker_supports_the_documented_keywords() {
    let schema = json!({"type":"object","required":["a"],"additionalProperties":false,"properties":{
        "a":{"type":"integer","minimum":1,"maximum":3},
        "b":{"type":["string","null"],"enum":["x",null]},
        "c":{"type":"array","maxItems":2,"items":{"type":"boolean"}}
    }});
    assert!(registry::check(&schema, &json!({"a":2,"b":"x","c":[true]}), "p").is_ok());
    for bad in [
        json!({}),
        json!({"a":1.5}),
        json!({"a":4}),
        json!({"a":1,"b":"y"}),
        json!({"a":1,"c":[1]}),
        json!({"a":1,"c":[true,true,true]}),
        json!({"a":1,"z":0}),
    ] {
        assert!(registry::check(&schema, &bad, "p").is_err(), "{bad}");
    }
}

/// Grant fingerprints computed from descriptor declarations equal the values
/// the pre-registry code computed (captured from main before Milestone C), so
/// every existing grant stays valid.
#[test]
fn grant_fingerprints_are_unchanged_by_the_registry() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let w: Workflow = serde_json::from_value(json!({"schemaVersion":1,"id":"g","name":"G","nodes":[
        {"id":"r","type":"file.read","parameters":{"path":"a.txt"}},
        {"id":"c","type":"file.create","parameters":{"folder":"out","path":"b.txt","text":"x"}},
        {"id":"h","type":"http.request","parameters":{"url":"https://api.example.com/v1","method":"POST","credential":"tok"}},
        {"id":"x","type":"http.request","parameters":{"url":"{{input.url}}"}}
    ]}))
    .unwrap();
    e.save(&w).unwrap();
    e.grant_folder("g", "default", folder.path(), false)
        .unwrap();
    e.grant_folder("g", "out", folder.path(), true).unwrap();
    e.grant_http("g", "https://api.example.com", &["POST".into()])
        .unwrap();
    let golden = [
        (
            "fs.read",
            "ce479dbbdd2b419b8089163b6e1c1cbf9d0fe2fb0c929808ec8b5141cbf88ad8",
        ),
        (
            "fs.write",
            "2144d2cde17f5bae7aa704b6b65449b664cc6edb045d17be8dd720b7282e2ba6",
        ),
        (
            "net.http",
            "27a385706169d30313c6590a991f999d3880901f97ed2892139202dc804cfecb",
        ),
    ];
    let grants = e.grants(Some("g")).unwrap();
    for (capability, fingerprint) in golden {
        let g = grants
            .iter()
            .find(|g| g["capability"] == capability)
            .unwrap();
        assert_eq!(g["fingerprint"], fingerprint, "{capability}");
    }
}

#[test]
fn catalogue_lists_built_ins_and_plugins_without_new_capabilities() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let plugin: nodin_core::Plugin = serde_json::from_value(json!({
        "schemaVersion":1,"id":"greet","name":"Greeting","version":"1.0.0",
        "base":"data.set","description":"Says hello","parameters":{"value":"hello"}
    }))
    .unwrap();
    e.install_unsigned_plugin(&plugin, false).unwrap();
    let catalog = e.node_catalog().unwrap();
    assert_eq!(catalog.len(), 21);
    let entry = e.node_type("plugin.greet").unwrap();
    assert_eq!(entry["title"], "Greeting");
    assert_eq!(entry["plugin"]["base"], "data.set@1");
    assert_eq!(entry["capabilities"], json!([]));
    assert_eq!(
        entry["parameters"]["properties"]["value"]["default"],
        "hello"
    );
    assert_eq!(
        e.node_type("http.request").unwrap()["capabilities"],
        json!(["net.http", "credential.use"])
    );
    assert!(e.node_type("plugin.missing").is_err());
}

#[tokio::test]
async fn runs_pinned_to_a_newer_expression_language_or_unknown_type_do_not_continue() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let mut w = workflow(json!([
        {"id":"gate","type":"flow.approval"},
        {"id":"after","type":"data.set","parameters":{"value":"{{input}}"}}
    ]));
    w.connections = serde_json::from_value(json!([{"from":"gate","to":"after"}])).unwrap();
    e.save(&w).unwrap();
    let db = rusqlite::Connection::open(state.path().join("nodin-rust.sqlite")).unwrap();
    for (field, value, message) in [
        (
            "expressionLanguage",
            json!(nodin_core::expr::LATEST + 1),
            "expression language version 3",
        ),
        (
            "nodeTypes",
            json!({"gate":"flow.approval@1","after":"data.set@7"}),
            "Unsupported node type",
        ),
    ] {
        let waiting = e.run("w", json!("x")).await.unwrap();
        let id = waiting["id"].as_str().unwrap();
        let mut record = e.run_record(id).unwrap();
        record[field] = value;
        db.execute(
            "UPDATE runs SET body=?, format=1 WHERE id=?",
            rusqlite::params![record.to_string(), id],
        )
        .unwrap();
        let err = e.approve(id).await.unwrap_err().to_string();
        assert!(err.contains(message), "{err}");
        // Refused before any state change.
        assert_eq!(e.run_record(id).unwrap()["status"], "waiting_approval");
    }
}

#[test]
fn generated_node_reference_is_current() {
    // Regenerate with: n3n nodes docs > docs/workflow-engine/node-reference.md
    let committed =
        include_str!("../../../docs/workflow-engine/node-reference.md").replace("\r\n", "\n");
    assert_eq!(
        nodin_core::registry::reference_markdown(),
        committed,
        "docs/workflow-engine/node-reference.md is stale: run `n3n nodes docs`"
    );
    for d in nodin_core::registry::descriptors() {
        assert!(committed.contains(&format!("## {}", d.type_id())));
    }
}
