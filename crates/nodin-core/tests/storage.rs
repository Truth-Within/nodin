//! Normalized run storage (H1, ADR-003/ADR-014): lossless conversion of runs
//! stored as whole JSON bodies, constant-size checkpoints (LF-3, bytes part),
//! blob storage with integrity checks, and run events.
use nodin_core::{Engine, Workflow};
use serde_json::{json, Value};

fn wf(id: &str, nodes: Value, connections: Value) -> Workflow {
    serde_json::from_value(json!({
        "schemaVersion": 1, "id": id, "name": id, "nodes": nodes,
        "connections": connections, "settings": {"expressionLanguage": 2}
    }))
    .unwrap()
}

fn db(root: &std::path::Path) -> rusqlite::Connection {
    rusqlite::Connection::open(root.join("nodin-rust.sqlite")).unwrap()
}

/// Turn a current database back into the schema-8 layout (whole JSON bodies),
/// as the previous release left it.
fn downgrade_to_schema_8(root: &std::path::Path, records: &[Value]) {
    let conn = db(root);
    conn.execute_batch(
        "DELETE FROM migrations WHERE version>=9;
         DROP TABLE run_snapshots; DROP TABLE node_runs; DROP TABLE blobs; DROP TABLE run_events;
         DROP TABLE jobs; DROP TABLE wakeups;
         DROP TABLE runs;
         CREATE TABLE runs(id TEXT PRIMARY KEY,workflow_id TEXT,status TEXT,body TEXT,created REAL);
         CREATE TABLE schedules(id TEXT PRIMARY KEY,interval REAL,next REAL);
         INSERT INTO schedules VALUES('plain', 300, 1234.5);",
    )
    .unwrap();
    for r in records {
        conn.execute(
            "INSERT INTO runs VALUES(?,?,?,?,?)",
            rusqlite::params![
                r["id"].as_str(),
                r["workflow_id"].as_str(),
                r["status"].as_str(),
                r.to_string(),
                r["created"].as_f64()
            ],
        )
        .unwrap();
    }
}

#[tokio::test]
async fn whole_body_runs_convert_losslessly_and_keep_working() {
    let state = tempfile::tempdir().unwrap();
    let records = {
        let e = Engine::open(state.path()).unwrap();
        e.save(&wf(
            "child",
            json!([{"id":"double","type":"data.set","parameters":{"value":"{{ input * 2 }}"}}]),
            json!([]),
        ))
        .unwrap();
        let rich = wf(
            "rich",
            json!([
                {"id":"start","type":"data.set","parameters":{"value":[1,2,3]}},
                {"id":"each","type":"flow.loop","parameters":{"items":"{{ nodes.start }}"}},
                {"id":"sub","type":"flow.subworkflow","parameters":{"workflow":"child","input":"{{ item }}"}},
                {"id":"var","type":"data.setVariable","parameters":{"name":"total","value":"{{ len(nodes.each) }}"}},
                {"id":"big","type":"data.set","parameters":{"value":"x".repeat(70000)}}
            ]),
            json!([
                {"from":"start","to":"each"},
                {"from":"each","to":"sub","port":"body"},
                {"from":"each","to":"var","port":"done"},
                {"from":"var","to":"big"}
            ]),
        );
        e.save(&rich).unwrap();
        e.save(&wf(
            "plain",
            json!([{"id":"a","type":"data.set","parameters":{"value":1}}]),
            json!([]),
        ))
        .unwrap();
        e.save(&wf(
            "timer",
            json!([{"id":"pause","type":"flow.wait","parameters":{"mode":"time","seconds":3600}}]),
            json!([]),
        ))
        .unwrap();
        e.save(&wf(
            "gate",
            json!([
                {"id":"ok","type":"flow.approval"},
                {"id":"after","type":"data.set","parameters":{"value":"approved"}}
            ]),
            json!([{"from":"ok","to":"after"}]),
        ))
        .unwrap();
        e.save(&wf(
            "fails",
            json!([{"id":"bad","type":"data.set","parameters":{"value":"{{ nope( }}"}}]),
            json!([]),
        ))
        .ok();
        let mut records = vec![];
        let r = e.run("rich", json!({"n": 1})).await.unwrap();
        assert_eq!(r["status"], "succeeded", "{r}");
        records.push(r);
        records.push(e.run("plain", Value::Null).await.unwrap());
        let mut t = e.run("timer", Value::Null).await.unwrap();
        t.as_object_mut().unwrap().remove("waitToken");
        records.push(t);
        records.push(e.run("gate", Value::Null).await.unwrap());
        // Store as the old release did and read back as the clients saw it.
        records
            .iter()
            .map(|r| e.run_record(r["id"].as_str().unwrap()).unwrap())
            .collect::<Vec<_>>()
    };
    downgrade_to_schema_8(state.path(), &records);

    let e = Engine::open(state.path())
        .unwrap()
        .with_verified_checkpoints();
    let conn = db(state.path());
    let legacy: i64 = conn
        .query_row("SELECT COUNT(*) FROM runs WHERE format=1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(legacy, 0, "every legacy row converts");
    for r in &records {
        let id = r["id"].as_str().unwrap();
        assert_eq!(
            &e.run_record(id).unwrap(),
            r,
            "run {id} must read back identically"
        );
    }
    // runs() returns the same list as before, newest first.
    let listed = e.runs().unwrap();
    assert_eq!(listed.len(), records.len());
    for r in &listed {
        assert!(records.contains(r));
    }
    // The pre-migration backup exists.
    let backups: Vec<_> = std::fs::read_dir(state.path().join("backups"))
        .unwrap()
        .map(|d| d.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        backups.iter().any(|b| b.starts_with("nodin-rust-schema8-")),
        "{backups:?}"
    );
    // The interval schedule moved to wakeups unchanged.
    assert_eq!(
        e.schedules().unwrap(),
        vec![json!({"id":"plain","interval":300.0,"next":1234.5})]
    );
    // The waiting timer got its durable wakeup.
    let timer = &records[2];
    let wakeups = e.wakeups(timer["id"].as_str()).unwrap();
    assert_eq!(wakeups.len(), 1);
    assert_eq!(wakeups[0]["state"], "pending");
    assert_eq!(wakeups[0]["wait"], timer["wait"]["id"]);
    assert_eq!(wakeups[0]["dueAt"], timer["wait"]["dueAt"]);
    // Converted runs keep working: approve the gate.
    let done = e.approve(records[3]["id"].as_str().unwrap()).await.unwrap();
    assert_eq!(done["status"], "succeeded");
    assert_eq!(done["nodes"]["after"]["output"], "approved");
}

#[tokio::test]
async fn a_row_that_cannot_convert_stays_readable() {
    let state = tempfile::tempdir().unwrap();
    let record = {
        let e = Engine::open(state.path()).unwrap();
        e.save(&wf(
            "plain",
            json!([{"id":"a","type":"data.set","parameters":{"value":1}}]),
            json!([]),
        ))
        .unwrap();
        let r = e.run("plain", Value::Null).await.unwrap();
        e.run_record(r["id"].as_str().unwrap()).unwrap()
    };
    // A record whose loop says it has iterations it does not hold cannot be
    // reassembled identically: conversion must leave it as it was.
    let mut odd = record.clone();
    odd["id"] = json!("00000000-0000-4000-8000-000000000001");
    odd["nodes"]["a"]["iterations"] = json!(3);
    downgrade_to_schema_8(state.path(), &[record.clone(), odd.clone()]);
    let e = Engine::open(state.path()).unwrap();
    let format: i64 = db(state.path())
        .query_row(
            "SELECT format FROM runs WHERE id=?",
            [odd["id"].as_str()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(format, 1);
    assert_eq!(e.run_record(odd["id"].as_str().unwrap()).unwrap(), odd);
    assert_eq!(
        e.run_record(record["id"].as_str().unwrap()).unwrap(),
        record
    );
}

#[tokio::test]
async fn checkpoints_write_only_what_changed() {
    // LF-3, size part: bytes per node checkpoint stay within ±20 % of the
    // median for every workflow size (the timing part is the release
    // benchmark, see `examples/checkpoints.rs`).
    for n in [50usize, 100, 200, 500] {
        let state = tempfile::tempdir().unwrap();
        let e = Engine::open(state.path()).unwrap().with_checkpoint_stats();
        let nodes: Vec<Value> = (0..n)
            .map(|i| json!({"id": format!("n{i:03}"), "type": "data.set", "parameters": {"value": "y".repeat(2048)}}))
            .collect();
        let connections: Vec<Value> = (1..n)
            .map(|i| json!({"from": format!("n{:03}", i - 1), "to": format!("n{i:03}")}))
            .collect();
        e.save(&wf("chain", json!(nodes), json!(connections)))
            .unwrap();
        let r = e.run("chain", Value::Null).await.unwrap();
        assert_eq!(r["status"], "succeeded");
        let stats = e.checkpoint_stats();
        assert_eq!(
            stats.len(),
            2 * n,
            "a start and a finish checkpoint per node"
        );
        let mut per_node: Vec<usize> = stats.chunks(2).map(|c| c[0].bytes + c[1].bytes).collect();
        let first = per_node[0];
        let last = per_node[n - 1];
        per_node.sort();
        let median = per_node[n / 2] as f64;
        for b in &per_node {
            let ratio = *b as f64 / median;
            assert!(
                (0.8..=1.2).contains(&ratio),
                "n={n}: {b} bytes vs median {median}"
            );
        }
        assert!(
            last as f64 <= first as f64 * 1.2,
            "n={n}: last {last} vs first {first}"
        );
    }
}

#[tokio::test]
async fn large_outputs_are_verified_blobs() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path())
        .unwrap()
        .with_verified_checkpoints();
    e.save(&wf(
        "big",
        json!([{"id":"big","type":"data.set","parameters":{"value":"z".repeat(100000)}}]),
        json!([]),
    ))
    .unwrap();
    let r = e.run("big", Value::Null).await.unwrap();
    assert_eq!(r["status"], "succeeded", "{r}");
    let id = r["id"].as_str().unwrap();
    assert_eq!(e.run_record(id).unwrap(), r);
    let conn = db(state.path());
    let hash: String = conn
        .query_row(
            "SELECT blob FROM node_runs WHERE run_id=? AND blob IS NOT NULL",
            [id],
            |r| r.get(0),
        )
        .unwrap();
    let path = state
        .path()
        .join("blobs/sha256")
        .join(&hash[..2])
        .join(&hash);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let refs: i64 = conn
        .query_row("SELECT refs FROM blobs WHERE hash=?", [&hash], |r| r.get(0))
        .unwrap();
    assert_eq!(refs, 1);
    // Tampering is detected on read, never served.
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[10] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    let err = e.run_record(id).unwrap_err().to_string();
    assert!(err.contains("integrity"), "{err}");
    let report = e.doctor().unwrap();
    let blobs = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["check"] == "blobs")
        .unwrap()
        .clone();
    assert_eq!(blobs["status"], "fail", "{blobs}");
}

#[tokio::test]
async fn every_node_transition_is_a_run_event() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&wf(
        "two",
        json!([
            {"id":"a","type":"data.set","parameters":{"value":1}},
            {"id":"b","type":"data.set","parameters":{"value":2}}
        ]),
        json!([{"from":"a","to":"b"}]),
    ))
    .unwrap();
    let r = e.run("two", Value::Null).await.unwrap();
    let events = e.run_events(r["id"].as_str().unwrap(), 0, 100).unwrap();
    let kinds: Vec<&str> = events
        .iter()
        .map(|ev| ev["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "run.started",
            "node.started",
            "node.succeeded",
            "node.started",
            "node.succeeded",
            "run.succeeded"
        ]
    );
    let trace = events[0]["traceId"].as_str().unwrap();
    assert_eq!(trace.len(), 32);
    assert!(events.iter().all(|ev| ev["traceId"] == json!(trace)));
    assert!(events[2]["data"]["durationMs"].is_u64());
    // Events are paged by sequence number.
    let after = events[2]["seq"].as_i64().unwrap();
    assert_eq!(
        e.run_events(r["id"].as_str().unwrap(), after, 100)
            .unwrap()
            .len(),
        3
    );
}

#[tokio::test]
async fn the_wal_is_checkpointed_off_the_write_path_and_truncated_on_close() {
    let state = tempfile::tempdir().unwrap();
    let wal = state.path().join("nodin-rust.sqlite-wal");
    let ids = {
        let e = Engine::open(state.path()).unwrap();
        e.save(&wf(
            "fat",
            json!([{"id":"a","type":"data.set","parameters":{"value":"w".repeat(30_000)}}]),
            json!([]),
        ))
        .unwrap();
        let mut ids = vec![];
        for _ in 0..200 {
            ids.push(e.run("fat", Value::Null).await.unwrap()["id"].clone());
        }
        // Writers never checkpoint inline; the WAL grew past the threshold.
        assert!(std::fs::metadata(&wal).unwrap().len() > 0);
        ids
    };
    // The maintenance thread truncates the WAL once the engine is dropped.
    let mut size = u64::MAX;
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        size = std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
        if size == 0 {
            break;
        }
    }
    assert_eq!(size, 0, "WAL truncated after close");
    let e = Engine::open(state.path()).unwrap();
    assert_eq!(e.doctor().unwrap()["checks"][0]["status"], "pass");
    for id in ids {
        assert_eq!(
            e.run_record(id.as_str().unwrap()).unwrap()["status"],
            "succeeded"
        );
    }
}
