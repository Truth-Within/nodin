//! Parallel execution and execution budgets (H1, LF-2): bounded concurrency
//! per run and per process, deterministic expression scope, partial failure,
//! cancellation of running branches, and budget stops recorded in history.
use nodin_core::{Engine, Workflow};
use serde_json::{json, Value};
use std::time::Instant;

fn wf(id: &str, nodes: Value, connections: Value, settings: Value) -> Workflow {
    let mut settings = settings;
    settings["expressionLanguage"] = json!(2);
    serde_json::from_value(json!({
        "schemaVersion": 1, "id": id, "name": id, "nodes": nodes,
        "connections": connections, "settings": settings
    }))
    .unwrap()
}

fn delays(n: usize, seconds: f64) -> Value {
    json!((0..n)
        .map(|i| json!({"id": format!("d{i}"), "type": "flow.delay", "parameters": {"seconds": seconds}}))
        .collect::<Vec<_>>())
}

fn engine() -> (tempfile::TempDir, Engine) {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path())
        .unwrap()
        .with_verified_checkpoints();
    (state, e)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ten_branches_run_together_up_to_the_limit() {
    // LF-2: concurrency 10 → under 1.5 s; limit 2 → 4.5 to 6 s.
    let (_s, e) = engine();
    e.save(&wf(
        "wide",
        delays(10, 1.0),
        json!([]),
        json!({"concurrency": 10}),
    ))
    .unwrap();
    let started = Instant::now();
    let r = e.run("wide", Value::Null).await.unwrap();
    let wide = started.elapsed().as_secs_f64();
    assert_eq!(r["status"], "succeeded", "{r}");
    assert!(wide < 1.5, "concurrency 10 took {wide} s");

    e.save(&wf(
        "narrow",
        delays(10, 1.0),
        json!([]),
        json!({"concurrency": 2}),
    ))
    .unwrap();
    let started = Instant::now();
    let r = e.run("narrow", Value::Null).await.unwrap();
    let narrow = started.elapsed().as_secs_f64();
    assert_eq!(r["status"], "succeeded", "{r}");
    assert!((4.5..=6.0).contains(&narrow), "limit 2 took {narrow} s");

    // Without the setting a workflow stays sequential, as before H1.
    e.save(&wf("plain", delays(3, 0.3), json!([]), json!({})))
        .unwrap();
    let started = Instant::now();
    e.run("plain", Value::Null).await.unwrap();
    assert!(started.elapsed().as_secs_f64() >= 0.9);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_process_wide_limit_bounds_every_run() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path())
        .unwrap()
        .with_global_concurrency(2);
    e.save(&wf(
        "wide",
        delays(4, 0.5),
        json!([]),
        json!({"concurrency": 10}),
    ))
    .unwrap();
    let started = Instant::now();
    let r = e.run("wide", Value::Null).await.unwrap();
    assert_eq!(r["status"], "succeeded");
    let took = started.elapsed().as_secs_f64();
    assert!((0.95..2.0).contains(&took), "global limit 2 took {took} s");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn branches_merge_and_see_only_their_upstream() {
    let (_s, e) = engine();
    let w = wf(
        "diamond",
        json!([
            {"id":"start","type":"data.set","parameters":{"value":5}},
            {"id":"slow","type":"flow.delay","parameters":{"seconds":0.3}},
            {"id":"left","type":"data.set","parameters":{"value":"{{ nodes.start + 1 }}"}},
            {"id":"peek","type":"data.set","parameters":{"value":"{{ nodes.slow }}"}},
            {"id":"join","type":"flow.merge","parameters":{"mode":"waitAll"}}
        ]),
        json!([
            {"from":"start","to":"slow"},
            {"from":"start","to":"left"},
            {"from":"start","to":"peek"},
            {"from":"slow","to":"join"},
            {"from":"left","to":"join"}
        ]),
        json!({"concurrency": 4}),
    );
    e.save(&w).unwrap();
    for _ in 0..3 {
        let r = e.run("diamond", json!({"k": 1})).await.unwrap();
        assert_eq!(r["status"], "succeeded", "{r}");
        assert_eq!(r["nodes"]["left"]["output"], 6);
        // `slow` is not upstream of `peek`: never visible, whatever the timing.
        assert_eq!(r["nodes"]["peek"]["output"], Value::Null);
        assert_eq!(r["nodes"]["join"]["output"], json!({"left": 6, "slow": 5}));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unhandled_failure_stops_running_siblings() {
    let (_s, e) = engine();
    e.save(&wf(
        "partial",
        json!([
            {"id":"long","type":"flow.delay","parameters":{"seconds":5}},
            {"id":"boom","type":"flow.fail","parameters":{"message":"broken"}},
            {"id":"fine","type":"data.set","parameters":{"value":1}}
        ]),
        json!([{"from":"fine","to":"boom"}]),
        json!({"concurrency": 3}),
    ))
    .unwrap();
    let started = Instant::now();
    let r = e.run("partial", Value::Null).await.unwrap();
    assert!(started.elapsed().as_secs_f64() < 2.0);
    assert_eq!(r["status"], "failed");
    assert_eq!(r["nodes"]["boom"]["status"], "failed");
    assert_eq!(r["nodes"]["long"]["status"], "cancelled");
    assert!(r["nodes"]["long"]["error"]
        .as_str()
        .unwrap()
        .contains("boom"));
    // Completed siblings keep their results.
    assert_eq!(r["nodes"]["fine"]["output"], 1);

    // A handled failure does not stop siblings.
    e.save(&wf(
        "handled",
        json!([
            {"id":"wait","type":"flow.delay","parameters":{"seconds":0.3}},
            {"id":"boom","type":"flow.fail","parameters":{"message":"broken"}},
            {"id":"caught","type":"data.set","parameters":{"value":"{{ input.error }}"}}
        ]),
        json!([{"from":"boom","to":"caught","port":"error"}]),
        json!({"concurrency": 3}),
    ))
    .unwrap();
    let r = e.run("handled", Value::Null).await.unwrap();
    assert_eq!(r["status"], "succeeded", "{r}");
    assert_eq!(r["nodes"]["wait"]["status"], "succeeded");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancellation_reaches_every_running_branch() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&wf(
        "wide",
        delays(3, 10.0),
        json!([]),
        json!({"concurrency": 3}),
    ))
    .unwrap();
    let runner = e.clone();
    let task = tokio::spawn(async move { runner.run("wide", Value::Null).await });
    let id = loop {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        if let Some(r) = e.runs().unwrap().first() {
            let running = (0..3)
                .filter(|i| r["nodes"][format!("d{i}")]["status"] == "running")
                .count();
            if running == 3 {
                break r["id"].as_str().unwrap().to_owned();
            }
        }
    };
    let started = Instant::now();
    e.cancel(&id).unwrap();
    let r = task.await.unwrap().unwrap();
    assert!(started.elapsed().as_secs_f64() < 1.0);
    assert_eq!(r["status"], "cancelled");
    for i in 0..3 {
        assert_eq!(r["nodes"][format!("d{i}")]["status"], "cancelled");
    }
    assert_eq!(e.run_record(&id).unwrap()["status"], "cancelled");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_timeout_cancels_only_that_branch() {
    let (_s, e) = engine();
    let mut w = wf(
        "race",
        json!([
            {"id":"slow","type":"flow.delay","parameters":{"seconds":5},"timeout":0.2},
            {"id":"fast","type":"flow.delay","parameters":{"seconds":0.4}},
            {"id":"caught","type":"data.set","parameters":{"value":"timeout handled"}}
        ]),
        json!([{"from":"slow","to":"caught","port":"error"}]),
        json!({"concurrency": 2}),
    );
    e.save(&w).unwrap();
    let r = e.run("race", Value::Null).await.unwrap();
    assert_eq!(r["status"], "succeeded", "{r}");
    assert_eq!(r["nodes"]["slow"]["status"], "failed");
    assert!(r["nodes"]["slow"]["error"]
        .as_str()
        .unwrap()
        .contains("timed out"));
    assert_eq!(r["nodes"]["fast"]["status"], "succeeded");
    assert_eq!(r["nodes"]["caught"]["output"], "timeout handled");
    // The run deadline still wins over everything running.
    w.settings["timeout"] = json!(0.3);
    w.connections.clear();
    w.nodes[0].timeout = None;
    e.save(&w).unwrap();
    let r = e.run("race", Value::Null).await.unwrap();
    assert_eq!(r["status"], "timed_out");
    assert_eq!(r["errorCode"], "budget_exceeded");
    assert_eq!(r["budget"]["kind"], "duration");
}

#[tokio::test]
async fn exhausted_budgets_stop_the_run_with_a_classified_error() {
    let (_s, e) = engine();
    let chain = |n: usize, value: Value| -> (Value, Value) {
        let nodes: Vec<Value> = (0..n)
            .map(|i| json!({"id": format!("n{i}"), "type": "data.set", "parameters": {"value": value}}))
            .collect();
        let edges: Vec<Value> = (1..n)
            .map(|i| json!({"from": format!("n{}", i - 1), "to": format!("n{i}")}))
            .collect();
        (json!(nodes), json!(edges))
    };
    // Node executions.
    let (nodes, edges) = chain(5, json!(1));
    e.save(&wf(
        "count",
        nodes,
        edges,
        json!({"budgets": {"maxNodeExecutions": 3}}),
    ))
    .unwrap();
    let r = e.run("count", Value::Null).await.unwrap();
    assert_eq!(r["status"], "failed");
    assert_eq!(r["errorCode"], "budget_exceeded");
    assert_eq!(
        r["budget"],
        json!({"kind":"nodeExecutions","limit":3,"used":4})
    );
    assert_eq!(r["nodes"]["n2"]["status"], "succeeded");
    assert!(r["nodes"].get("n3").is_none());
    let events = e.run_events(r["id"].as_str().unwrap(), 0, 100).unwrap();
    let last = events.last().unwrap();
    assert_eq!(last["kind"], "run.failed");
    assert_eq!(last["data"]["errorCode"], "budget_exceeded");

    // Accumulated output (an error port does not catch a budget stop).
    let (nodes, mut edges) = chain(3, json!("o".repeat(2000)));
    edges
        .as_array_mut()
        .unwrap()
        .push(json!({"from":"n2","to":"n0","port":"error"}));
    let mut nodes = nodes;
    nodes
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"catch","type":"data.set","parameters":{"value":"caught"}}));
    let edges = json!([
        {"from":"n0","to":"n1"},{"from":"n1","to":"n2"},{"from":"n2","to":"catch","port":"error"}
    ]);
    e.save(&wf(
        "size",
        nodes,
        edges,
        json!({"budgets": {"maxOutputBytes": 5000}}),
    ))
    .unwrap();
    let r = e.run("size", Value::Null).await.unwrap();
    assert_eq!(r["status"], "failed", "{r}");
    assert_eq!(r["budget"]["kind"], "outputBytes");
    assert_eq!(r["nodes"]["n2"]["status"], "failed");
    assert_eq!(r["nodes"]["n2"]["errorCode"], "budget_exceeded");
    assert!(r["nodes"].get("catch").is_none());
    assert_eq!(r["nodes"]["n1"]["status"], "succeeded");

    // Checkpoints.
    let (nodes, edges) = chain(10, json!(1));
    e.save(&wf(
        "ckpt",
        nodes,
        edges,
        json!({"budgets": {"maxCheckpoints": 6}}),
    ))
    .unwrap();
    let r = e.run("ckpt", Value::Null).await.unwrap();
    assert_eq!(r["budget"]["kind"], "checkpoints");

    // Usage is recorded in every run.
    let (nodes, edges) = chain(2, json!(1));
    e.save(&wf("ok", nodes, edges, json!({}))).unwrap();
    let r = e.run("ok", Value::Null).await.unwrap();
    assert_eq!(r["usage"]["nodeExecutions"], 2);
    assert_eq!(r["usage"]["outputBytes"], 2);

    // Out-of-range settings are refused at save time.
    for bad in [
        json!({"concurrency": 0}),
        json!({"concurrency": 33}),
        json!({"budgets": {"maxNodeExecutions": 0}}),
        json!({"budgets": {"unknown": 1}}),
    ] {
        let (nodes, edges) = chain(1, json!(1));
        assert!(e.save(&wf("bad", nodes, edges, bad)).is_err());
    }
}

#[tokio::test]
async fn loop_and_depth_limits_are_classified_but_still_handleable() {
    let (_s, e) = engine();
    e.save(&wf(
        "loop",
        json!([
            {"id":"each","type":"flow.loop","parameters":{"items":[1,2,3],"maxIterations":2}},
            {"id":"body","type":"data.identity"},
            {"id":"caught","type":"data.set","parameters":{"value":"handled"}}
        ]),
        json!([
            {"from":"each","to":"body","port":"body"},
            {"from":"each","to":"caught","port":"error"}
        ]),
        json!({}),
    ))
    .unwrap();
    let r = e.run("loop", Value::Null).await.unwrap();
    assert_eq!(r["status"], "succeeded", "{r}");
    assert_eq!(r["nodes"]["each"]["errorCode"], "budget_exceeded");
    assert_eq!(r["nodes"]["each"]["budget"]["kind"], "loopIterations");
    assert_eq!(r["nodes"]["caught"]["output"], "handled");
}
