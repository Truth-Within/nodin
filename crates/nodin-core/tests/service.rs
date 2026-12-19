//! The timer service, jobs and leases (H1; ADR-004, ADR-010): due waits
//! resume exactly once — during normal operation, after a restart, with
//! duplicate delivery, interrupted processing, cancellation, manual resume
//! and a clock that moved back — without bypassing grants; schedules fire
//! through the job queue; competing executors never claim a job twice and a
//! dead executor's jobs are taken over after its lease (LF-9).
use nodin_core::{now, Engine, Workflow};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

fn waiting(seconds: f64) -> Workflow {
    serde_json::from_value(json!({
        "schemaVersion":1,"id":"w","name":"w","settings":{"expressionLanguage":2},
        "nodes":[
            {"id":"pause","type":"flow.wait","parameters":{"mode":"time","seconds":seconds}},
            {"id":"after","type":"data.set","parameters":{"value":"resumed"}}
        ],
        "connections":[{"from":"pause","to":"after"}]
    }))
    .unwrap()
}

fn db(root: &std::path::Path) -> rusqlite::Connection {
    rusqlite::Connection::open(root.join("nodin-rust.sqlite")).unwrap()
}

fn kinds(e: &Engine, run: &str) -> Vec<String> {
    e.run_events(run, 0, 1000)
        .unwrap()
        .iter()
        .map(|ev| ev["kind"].as_str().unwrap().to_owned())
        .collect()
}

/// Fire due wakeups and execute queued jobs until none is left.
async fn drain(e: &Engine) -> Vec<Value> {
    let mut outcomes = vec![];
    e.fire_due_wakeups().unwrap();
    while let Some(outcome) = e.work_one().await.unwrap() {
        outcomes.push(outcome);
    }
    outcomes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_service_resumes_a_due_wait_and_drains_on_stop() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&waiting(1.0)).unwrap();
    let r = e.run("w", Value::Null).await.unwrap();
    assert_eq!(r["status"], "waiting_timer");
    let id = r["id"].as_str().unwrap().to_owned();
    assert_eq!(e.wakeups(Some(&id)).unwrap()[0]["state"], "pending");

    let service = e.clone();
    let task =
        tokio::spawn(async move { service.serve_with(4, Duration::from_secs(5)).await.unwrap() });
    let deadline = Instant::now() + Duration::from_secs(10);
    while e.run_record(&id).unwrap()["status"] != "succeeded" {
        assert!(Instant::now() < deadline, "the wait never resumed");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let r = e.run_record(&id).unwrap();
    assert_eq!(r["nodes"]["after"]["output"], "resumed");
    assert_eq!(r["waits"].as_array().unwrap().len(), 1);
    let wakeup = &e.wakeups(Some(&id)).unwrap()[0];
    assert_eq!(wakeup["state"], "consumed");
    let events = kinds(&e, &id);
    for kind in [
        "wait.scheduled",
        "wait.due",
        "wait.resumed",
        "run.succeeded",
    ] {
        assert!(
            events.iter().any(|k| k == kind),
            "{kind} missing: {events:?}"
        );
    }
    assert!(e.service_status().unwrap()["running"].as_bool().unwrap());
    assert_eq!(e.stop_service().unwrap()["mode"], "drain");
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();
    assert!(!e.service_status().unwrap()["running"].as_bool().unwrap());
    assert!(!state.path().join("service.json").exists());
}

#[tokio::test]
async fn a_wait_due_while_stopped_resumes_after_restart() {
    let state = tempfile::tempdir().unwrap();
    let id = {
        let e = Engine::open(state.path()).unwrap();
        e.save(&waiting(0.5)).unwrap();
        let r = e.run("w", Value::Null).await.unwrap();
        r["id"].as_str().unwrap().to_owned()
    };
    tokio::time::sleep(Duration::from_millis(700)).await;
    let e = Engine::open(state.path()).unwrap();
    let outcomes = drain(&e).await;
    assert_eq!(outcomes.len(), 1, "{outcomes:?}");
    let r = e.run_record(&id).unwrap();
    assert_eq!(r["status"], "succeeded");
    // Late by the time the service was not running, and reported as such.
    let due = e.run_events(&id, 0, 100).unwrap();
    let late = due.iter().find(|ev| ev["kind"] == "wait.due").unwrap();
    assert!(late["data"]["lateBy"].as_f64().unwrap() > 0.1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 6)]
async fn duplicate_delivery_resumes_once() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&waiting(0.2)).unwrap();
    let mut ids = vec![];
    for _ in 0..10 {
        ids.push(
            e.run("w", Value::Null).await.unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Three executors fire and work at the same time.
    let mut tasks = vec![];
    for _ in 0..3 {
        let other = Engine::open(state.path()).unwrap();
        tasks.push(tokio::spawn(async move {
            for _ in 0..5 {
                drain(&other).await;
            }
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    let conn = db(state.path());
    for id in &ids {
        let r = e.run_record(id).unwrap();
        assert_eq!(r["status"], "succeeded");
        assert_eq!(r["waits"].as_array().unwrap().len(), 1, "resumed once");
        assert_eq!(r["nodes"]["after"]["attempts"], 1);
        let resumes: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM jobs WHERE run_id=? AND kind='resume_wait' AND state='done'",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(resumes, 1);
        assert_eq!(
            kinds(&e, id)
                .iter()
                .filter(|k| *k == "wait.resumed")
                .count(),
            1
        );
    }
    // Firing again finds nothing.
    assert_eq!(e.fire_due_wakeups().unwrap(), 0);
}

#[tokio::test]
async fn interrupted_timer_processing_is_completed_later() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap().with_lease_seconds(0.3);
    e.save(&waiting(0.1)).unwrap();
    let id = e.run("w", Value::Null).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    tokio::time::sleep(Duration::from_millis(200)).await;
    // Crash 1: the wakeup fired and queued its job, nothing executed it.
    assert_eq!(e.fire_due_wakeups().unwrap(), 1);
    drop(e);
    // Crash 2: an executor claimed the job and died before resuming.
    let dying = Engine::open(state.path()).unwrap().with_lease_seconds(0.3);
    let claim = dying.claim_next().unwrap().expect("queued job survives");
    assert_eq!(claim.kind, "resume_wait");
    drop(dying);
    tokio::time::sleep(Duration::from_millis(400)).await;
    let e = Engine::open(state.path()).unwrap();
    let recovered = e.recover_orphans().unwrap();
    assert_eq!(recovered[0]["decision"], "requeued", "{recovered:?}");
    drain(&e).await;
    let r = e.run_record(&id).unwrap();
    assert_eq!(r["status"], "succeeded");
    assert_eq!(r["waits"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn cancelled_and_hand_resumed_waits_ignore_their_wakeups() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&waiting(0.1)).unwrap();
    let cancelled = e.run("w", Value::Null).await.unwrap();
    let by_hand = e.run("w", Value::Null).await.unwrap();
    e.cancel(cancelled["id"].as_str().unwrap()).unwrap();
    assert_eq!(
        e.wakeups(cancelled["id"].as_str()).unwrap()[0]["state"],
        "cancelled"
    );
    let done = e
        .resume_wait(
            by_hand["id"].as_str().unwrap(),
            by_hand["wait"]["id"].as_str().unwrap(),
            None,
            true,
        )
        .await
        .unwrap();
    assert_eq!(done["status"], "succeeded");
    assert_eq!(
        e.wakeups(by_hand["id"].as_str()).unwrap()[0]["state"],
        "consumed"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(e.fire_due_wakeups().unwrap(), 0);
    assert!(e.work_one().await.unwrap().is_none());
    assert_eq!(
        e.run_record(cancelled["id"].as_str().unwrap()).unwrap()["status"],
        "cancelled"
    );
    assert_eq!(
        e.run_record(by_hand["id"].as_str().unwrap()).unwrap()["waits"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn a_wakeup_is_stale_once_its_wait_was_replaced() {
    // The run moved on (resumed by hand) after the wakeup fired: the job
    // finds the wait no longer active and does nothing.
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&waiting(0.1)).unwrap();
    let r = e.run("w", Value::Null).await.unwrap();
    let id = r["id"].as_str().unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(e.fire_due_wakeups().unwrap(), 1);
    e.resume_wait(id, r["wait"]["id"].as_str().unwrap(), None, false)
        .await
        .unwrap();
    let outcomes = drain(&e).await;
    assert_eq!(outcomes[0]["outcome"], "skipped", "{outcomes:?}");
    assert_eq!(
        e.run_record(id).unwrap()["waits"].as_array().unwrap().len(),
        1
    );
}

#[tokio::test]
async fn a_clock_that_moved_back_never_resumes_early() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&waiting(3600.0)).unwrap();
    let r = e.run("w", Value::Null).await.unwrap();
    let id = r["id"].as_str().unwrap();
    // The wakeup looks due (as if the clock had been ahead when it fired).
    db(state.path())
        .execute(
            "UPDATE wakeups SET due_at=? WHERE run_id=?",
            rusqlite::params![now() - 1.0, id],
        )
        .unwrap();
    let outcomes = drain(&e).await;
    assert_eq!(outcomes[0]["outcome"], "rescheduled", "{outcomes:?}");
    assert_eq!(e.run_record(id).unwrap()["status"], "waiting_timer");
    let wakeup = &e.wakeups(Some(id)).unwrap()[0];
    assert_eq!(wakeup["state"], "pending");
}

#[tokio::test]
async fn timer_resumes_do_not_bypass_grants() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("in.txt"), "secret").unwrap();
    let e = Engine::open(state.path()).unwrap();
    let w: Workflow = serde_json::from_value(json!({
        "schemaVersion":1,"id":"g","name":"g",
        "nodes":[
            {"id":"pause","type":"flow.wait","parameters":{"mode":"time","seconds":0.1}},
            {"id":"read","type":"file.read","parameters":{"path":"in.txt"}}
        ],
        "connections":[{"from":"pause","to":"read"}]
    }))
    .unwrap();
    e.save(&w).unwrap();
    let grant = e.grant_files("g", folder.path(), false).unwrap();
    let id = e.run("g", Value::Null).await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Revoked while waiting: the timer resume must not read the file.
    e.revoke_grant(grant["id"].as_str().unwrap()).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    drain(&e).await;
    let r = e.run_record(&id).unwrap();
    assert_eq!(r["status"], "failed", "{r}");
    assert!(r["nodes"]["read"]["output"].is_null());
    assert!(!r.to_string().contains("secret"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn schedules_fire_through_the_job_queue() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let w: Workflow = serde_json::from_value(json!({
        "schemaVersion":1,"id":"tick","name":"tick",
        "nodes":[{"id":"a","type":"data.set","parameters":{"value":1}}]
    }))
    .unwrap();
    e.save(&w).unwrap();
    e.schedule("tick", 1.0).unwrap();
    let service = e.clone();
    let task =
        tokio::spawn(async move { service.serve_with(2, Duration::from_secs(2)).await.unwrap() });
    tokio::time::sleep(Duration::from_millis(2600)).await;
    e.stop_service().unwrap();
    task.await.unwrap();
    let runs = e.runs().unwrap();
    assert!((1..=3).contains(&runs.len()), "{} runs", runs.len());
    for r in runs {
        assert_eq!(r["status"], "succeeded");
        assert_eq!(r["trigger"]["kind"], "schedule");
        assert_eq!(r["input"], json!({"scheduled": true}));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn competing_executors_never_claim_a_job_twice() {
    // LF-9: three executors, 100 queued runs, zero duplicate claims.
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let w: Workflow = serde_json::from_value(json!({
        "schemaVersion":1,"id":"q","name":"q",
        "nodes":[{"id":"a","type":"data.set","parameters":{"value":"{{input.n}}"}}]
    }))
    .unwrap();
    e.save(&w).unwrap();
    let mut ids = vec![];
    for n in 0..100 {
        let r = e.enqueue("q", json!({"n": n})).unwrap();
        assert_eq!(r["status"], "queued");
        ids.push(r["id"].as_str().unwrap().to_owned());
    }
    let mut tasks = vec![];
    for _ in 0..3 {
        let worker = Engine::open(state.path()).unwrap();
        tasks.push(tokio::spawn(async move {
            let mut done = 0;
            while let Some(outcome) = worker.work_one().await.unwrap() {
                if outcome["outcome"] == "succeeded" {
                    done += 1;
                }
            }
            (worker.owner().to_owned(), done)
        }));
    }
    let mut total = 0;
    for t in tasks {
        total += t.await.unwrap().1;
    }
    assert_eq!(total, 100);
    let conn = db(state.path());
    let duplicates: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM (SELECT run_id FROM jobs GROUP BY run_id HAVING COUNT(*)>1 OR MAX(attempts)>1)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(duplicates, 0);
    for id in &ids {
        let r = e.run_record(id).unwrap();
        assert_eq!(r["status"], "succeeded");
        assert_eq!(
            kinds(&e, id).iter().filter(|k| *k == "run.started").count(),
            1
        );
    }
}
