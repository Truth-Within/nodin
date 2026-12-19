//! LF-3 checkpoint benchmark: constant-cost (H1) versus whole-record
//! (before H1) checkpoints, for chains of N = 50, 100, 200 and 500 nodes with
//! 2 KiB outputs.
//!
//! - **new**: the engine's own checkpoints, measured inside the engine
//!   (`with_checkpoint_stats`): bytes written and time per node checkpoint.
//! - **old**: the pre-H1 method replayed on the same records — after each
//!   node, `INSERT OR REPLACE` of the whole record JSON into a `runs` table of
//!   a database with the same settings (WAL, default synchronous).
//!
//! Criteria (LF-3): bytes per checkpoint within ±20 % of the median for each
//! N, and p95 checkpoint time at k = N at most 2 × the p95 at k = 1. A single
//! position gives only one sample per repetition, which a stray fsync or WAL
//! checkpoint dominates, so "at k = 1" and "at k = N" pool the first and the
//! last 10 % of positions (at least 5) across all repetitions.
//!
//! `cargo run --release -p nodin-core --example checkpoints [-- --reps 10]`
use nodin_core::{Engine, Workflow};
use serde_json::{json, Value};
use std::time::Instant;

fn p95(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() as f64 * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(v.len() - 1)]
}
fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let reps: usize = args
        .iter()
        .position(|a| a == "--reps")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(10);
    let mut results = vec![];
    let mut pass = true;
    for n in [50usize, 100, 200, 500] {
        let nodes: Vec<Value> = (0..n)
            .map(|i| json!({"id": format!("n{i:03}"), "type": "data.set", "parameters": {"value": "y".repeat(2048)}}))
            .collect();
        let connections: Vec<Value> = (1..n)
            .map(|i| json!({"from": format!("n{:03}", i - 1), "to": format!("n{i:03}")}))
            .collect();
        let w: Workflow = serde_json::from_value(json!({
            "schemaVersion": 1, "id": "chain", "name": "chain",
            "nodes": nodes, "connections": connections
        }))?;
        // Per position k (node index): samples across repetitions.
        let mut new_time: Vec<Vec<f64>> = vec![vec![]; n];
        let mut new_bytes: Vec<f64> = vec![];
        let mut old_time: Vec<Vec<f64>> = vec![vec![]; n];
        let mut old_bytes: Vec<f64> = vec![];
        for _ in 0..reps {
            let dir = tempfile::tempdir()?;
            let e = Engine::open(dir.path())?.with_checkpoint_stats();
            e.save(&w)?;
            let r = e.run("chain", Value::Null).await?;
            anyhow::ensure!(r["status"] == "succeeded");
            let stats = e.checkpoint_stats();
            anyhow::ensure!(stats.len() == 2 * n);
            for (k, pair) in stats.chunks(2).enumerate() {
                // The finish checkpoint carries the node's output.
                new_time[k].push(pair[1].micros as f64);
                new_bytes.push(pair[1].bytes as f64);
            }
            // Replay the old method on the same record states.
            let old = rusqlite::Connection::open(dir.path().join("legacy.sqlite"))?;
            old.execute_batch(
                "PRAGMA journal_mode=WAL; CREATE TABLE runs(id TEXT PRIMARY KEY,workflow_id TEXT,status TEXT,body TEXT,created REAL);",
            )?;
            let mut state = r.clone();
            state["nodes"] = json!({});
            state["status"] = json!("running");
            for (k, samples) in old_time.iter_mut().enumerate() {
                let id = format!("n{k:03}");
                state["nodes"][&id] = r["nodes"][&id].clone();
                let body = state.to_string();
                let started = Instant::now();
                old.execute(
                    "INSERT OR REPLACE INTO runs VALUES(?,?,?,?,?)",
                    rusqlite::params![
                        state["id"].as_str(),
                        "chain",
                        "running",
                        body,
                        state["created"].as_f64()
                    ],
                )?;
                samples.push(started.elapsed().as_micros() as f64);
                old_bytes.push(body.len() as f64);
            }
        }
        let med = median(new_bytes.clone());
        let spread = new_bytes
            .iter()
            .map(|b| (b / med - 1.0).abs())
            .fold(0.0, f64::max);
        let window = (n / 10).max(5);
        let pool = |t: &[Vec<f64>], first: bool| -> Vec<f64> {
            let range = if first { 0..window } else { n - window..n };
            t[range].iter().flatten().copied().collect()
        };
        let new_first = p95(pool(&new_time, true));
        let new_last = p95(pool(&new_time, false));
        let old_first = p95(pool(&old_time, true));
        let old_last = p95(pool(&old_time, false));
        let bytes_ok = spread <= 0.2;
        let time_ok = new_last <= 2.0 * new_first;
        pass &= bytes_ok && time_ok;
        results.push(json!({
            "n": n,
            "window": window,
            "new": {
                "bytesPerCheckpointMedian": med,
                "bytesMaxDeviationFromMedian": spread,
                "p95MicrosAtK1": new_first,
                "p95MicrosAtKN": new_last,
                "ratioKNtoK1": new_last / new_first,
                "totalBytesPerRun": new_bytes.iter().sum::<f64>() / reps as f64,
            },
            "old": {
                "bytesAtK1": old_bytes[0],
                "bytesAtKN": old_bytes[n - 1],
                "p95MicrosAtK1": old_first,
                "p95MicrosAtKN": old_last,
                "ratioKNtoK1": old_last / old_first,
                "totalBytesPerRun": old_bytes.iter().sum::<f64>() / reps as f64,
            },
            "lf3": {"bytesWithin20Percent": bytes_ok, "p95RatioAtMost2": time_ok},
        }));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "benchmark": "LF-3 checkpoint cost",
            "platform": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
            "repetitions": reps,
            "results": results,
            "lf3Pass": pass,
            "note": "Single-host measurement; times include SQLite commit with default durability (WAL, synchronous FULL)."
        }))?
    );
    anyhow::ensure!(pass, "LF-3 criteria not met");
    Ok(())
}
