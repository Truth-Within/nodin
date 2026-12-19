//! Crash recovery across processes (H1; LF-4, LF-9). Executors are real
//! `n3n` processes killed with SIGKILL (TerminateProcess on Windows).
//!
//! - A killed executor's run is taken over within its lease plus one
//!   heartbeat period, without re-running completed nodes.
//! - Three worker processes on 100 queued runs never claim a job twice.
//! - Randomized kills during concurrent execution and checkpoint writes:
//!   after recovery the database passes `integrity_check`, completed outputs
//!   are intact, no completed side effect ran twice, idempotent runs resume
//!   by themselves and the others wait for review, within 10 s.
//!   `NODIN_KILL_ITERATIONS` (default 20; LF-4 asks 200 per OS, see the
//!   ignored `randomized_kills_lf4`) and `NODIN_KILL_SEED` make it repeatable.
use nodin_core::Engine;
use serde_json::{json, Value};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn n3n(home: &std::path::Path, lease: f64) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_n3n"));
    c.arg("--home")
        .arg(home)
        .env("NODIN_LEASE_SECONDS", lease.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c
}

fn save(home: &std::path::Path, w: Value) {
    let e = Engine::open(home).unwrap();
    e.save(&serde_json::from_value(w).unwrap()).unwrap();
}

#[test]
fn a_killed_executors_run_is_taken_over_after_its_lease() {
    let home = tempfile::tempdir().unwrap();
    let lease = 1.5;
    save(
        home.path(),
        json!({
            "schemaVersion":1,"id":"slow","name":"slow",
            "nodes":[
                {"id":"first","type":"data.set","parameters":{"value":1}},
                {"id":"nap","type":"flow.delay","parameters":{"seconds":3}},
                {"id":"last","type":"data.set","parameters":{"value":"done"}}
            ],
            "connections":[{"from":"first","to":"nap"},{"from":"nap","to":"last"}]
        }),
    );
    let mut child = n3n(home.path(), lease)
        .args(["workflow", "run", "slow"])
        .spawn()
        .unwrap();
    let e = Engine::open(home.path()).unwrap().with_lease_seconds(lease);
    let id = loop {
        if let Some(r) = e.runs().unwrap().first() {
            if r["nodes"]["nap"]["status"] == "running" {
                break r["id"].as_str().unwrap().to_owned();
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    child.kill().unwrap();
    child.wait().unwrap();
    let killed = Instant::now();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let taken = loop {
        let recovered = e.recover_orphans().unwrap();
        if let Some(r) = recovered.iter().find(|r| r["run"] == json!(id)) {
            break (killed.elapsed().as_secs_f64(), r["decision"].clone());
        }
        assert!(killed.elapsed().as_secs_f64() < 10.0, "never taken over");
        std::thread::sleep(Duration::from_millis(25));
    };
    // Within L + L/3 (plus the polling interval).
    assert!(
        taken.0 <= lease * 4.0 / 3.0 + 0.2,
        "taken over after {} s",
        taken.0
    );
    assert_eq!(taken.1, "recovering", "a delay is idempotent");
    let outcome = rt.block_on(e.work_one()).unwrap().unwrap();
    assert_eq!(outcome["outcome"], "succeeded", "{outcome}");
    let r = e.run_record(&id).unwrap();
    assert_eq!(
        r["nodes"]["first"]["attempts"], 1,
        "completed node not re-run"
    );
    assert_eq!(r["nodes"]["last"]["output"], "done");
    assert_eq!(r["recoveries"][0]["automatic"], true);
}

#[test]
fn three_worker_processes_never_claim_a_job_twice() {
    let home = tempfile::tempdir().unwrap();
    save(
        home.path(),
        json!({"schemaVersion":1,"id":"q","name":"q",
               "nodes":[{"id":"a","type":"data.set","parameters":{"value":1}}]}),
    );
    let e = Engine::open(home.path()).unwrap();
    for n in 0..100 {
        e.enqueue("q", json!({"n": n})).unwrap();
    }
    let workers: Vec<_> = (0..3)
        .map(|_| {
            n3n(home.path(), 30.0)
                .args(["service", "work", "--drain"])
                .spawn()
                .unwrap()
        })
        .collect();
    for mut w in workers {
        assert!(w.wait().unwrap().success());
    }
    let conn = rusqlite::Connection::open(home.path().join("nodin-rust.sqlite")).unwrap();
    let (jobs, claims, owners): (i64, i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), SUM(attempts), COUNT(DISTINCT owner) FROM jobs WHERE state='done'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((jobs, claims), (100, 100), "0 duplicate claims");
    assert!(owners >= 1);
    let runs = e.runs_page(None, 500, None).unwrap();
    assert_eq!(runs.len(), 100);
    assert!(runs.iter().all(|r| r["status"] == "succeeded"));
}

/// xorshift64*: a small seeded generator, so a failing seed can be replayed.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

fn run_randomized_kills(iterations: usize, seed: u64) {
    let home = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let lease = 0.5;
    // Two concurrent branches; file.create refuses to overwrite, so a
    // completed side effect that ran twice fails loudly.
    let mut nodes = vec![];
    let mut edges = vec![];
    for branch in ["a", "b"] {
        for step in 0..3 {
            let id = format!("{branch}{step}");
            nodes.push(json!({"id": format!("{id}w"), "type": "file.create",
                "parameters": {"path": format!("{{{{ run.id }}}}-{id}.txt"), "text": id}}));
            nodes.push(json!({"id": format!("{id}d"), "type": "flow.delay",
                "parameters": {"seconds": 0.05}}));
            edges.push(json!({"from": format!("{id}w"), "to": format!("{id}d")}));
            if step > 0 {
                edges.push(
                    json!({"from": format!("{branch}{}d", step - 1), "to": format!("{id}w")}),
                );
            }
        }
    }
    save(
        home.path(),
        json!({"schemaVersion":1,"id":"crash","name":"crash",
               "settings":{"expressionLanguage":2,"concurrency":2},
               "nodes": nodes, "connections": edges}),
    );
    let e = Engine::open(home.path()).unwrap().with_lease_seconds(lease);
    e.grant_files("crash", files.path(), true).unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut rng = Rng(seed);
    let (mut automatic, mut review, mut finished, mut early) = (0, 0, 0, 0);
    for i in 0..iterations {
        let before: Vec<String> = e
            .runs_page(None, 1, None)
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect();
        let mut child = n3n(home.path(), lease)
            .args(["workflow", "run", "crash"])
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(30 + rng.next() % 300));
        let _ = child.kill();
        child.wait().unwrap();
        let Some(run) = e.runs_page(None, 1, None).unwrap().into_iter().next() else {
            early += 1;
            continue;
        };
        let id = run["id"].as_str().unwrap().to_owned();
        if before.contains(&id) {
            early += 1;
            continue; // Killed before the run was created.
        }
        let at_kill = e.run_record(&id).unwrap();
        let started = Instant::now();
        let state = loop {
            e.recover_orphans().unwrap();
            while let Some(outcome) = rt.block_on(e.work_one()).unwrap() {
                assert!(
                    outcome.get("error").is_none(),
                    "iteration {i} seed {seed}: {outcome}"
                );
            }
            let status = e.run_record(&id).unwrap()["status"]
                .as_str()
                .unwrap()
                .to_owned();
            if ["succeeded", "failed", "interrupted"].contains(&status.as_str()) {
                break status;
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "iteration {i} seed {seed}: still {status} after 10 s"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        let r = e.run_record(&id).unwrap();
        assert_ne!(state, "failed", "iteration {i} seed {seed}: {r}");
        match (state.as_str(), at_kill["status"].as_str()) {
            ("succeeded", Some("succeeded")) => finished += 1,
            ("succeeded", _) => automatic += 1,
            _ => review += 1,
        }
        // Completed outputs are intact and their side effects ran once.
        for (node, rec) in at_kill["nodes"].as_object().unwrap() {
            if rec["status"] == "succeeded" {
                assert_eq!(r["nodes"][node]["output"], rec["output"], "iteration {i}");
                assert_eq!(
                    r["nodes"][node]["attempts"], rec["attempts"],
                    "iteration {i}"
                );
            }
        }
        for (node, rec) in r["nodes"].as_object().unwrap() {
            if node.ends_with('w') && rec["status"] == "succeeded" {
                let path = files.path().join(format!("{id}-{}.txt", &node[..2]));
                assert_eq!(std::fs::read_to_string(path).unwrap(), node[..2]);
            }
        }
        if state == "interrupted" {
            // Review state: a file write was in flight. Nothing re-ran it.
            let in_flight: Vec<&String> = r["nodes"]
                .as_object()
                .unwrap()
                .iter()
                .filter(|(_, rec)| rec["status"] == "running")
                .map(|(n, _)| n)
                .collect();
            assert!(
                in_flight.iter().any(|n| n.ends_with('w')),
                "iteration {i}: {r}"
            );
        }
    }
    let conn = rusqlite::Connection::open(home.path().join("nodin-rust.sqlite")).unwrap();
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    eprintln!(
        "randomized kills: {iterations} iterations, seed {seed}: {automatic} resumed automatically, {review} wait for review, {finished} finished before the kill, {early} killed before the run existed"
    );
    assert!(automatic + review > 0, "no kill landed during a run");
}

fn env_or(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[test]
fn randomized_kills() {
    run_randomized_kills(
        env_or("NODIN_KILL_ITERATIONS", 20) as usize,
        env_or("NODIN_KILL_SEED", 0x5EED_0001),
    );
}

#[test]
#[ignore = "LF-4 full run: 200 iterations (about 3 minutes)"]
fn randomized_kills_lf4() {
    run_randomized_kills(200, env_or("NODIN_KILL_SEED", 0x5EED_0004));
}
