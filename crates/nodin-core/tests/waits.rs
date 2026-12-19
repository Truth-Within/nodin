//! Durable waits (ADR-010): a waiting run is persisted, survives an engine
//! restart, resumes once (by id, or by the single-use token for event waits),
//! refuses early timer resumes unless asked, and can be cancelled.
use nodin_core::{Engine, Workflow};
use serde_json::{json, Value};

fn waiting_workflow(params: Value) -> Workflow {
    serde_json::from_value(json!({
        "schemaVersion":1,"id":"w","name":"w","settings":{"expressionLanguage":2},
        "nodes":[
            {"id":"before","type":"data.set","parameters":{"value":"{{ input.n + 1 }}"}},
            {"id":"pause","type":"flow.wait","parameters":params},
            {"id":"after","type":"data.set","parameters":{"value":{"got":"{{input}}","before":"{{nodes.before}}"}}}
        ],
        "connections":[{"from":"before","to":"pause"},{"from":"pause","to":"after"}]
    }))
    .unwrap()
}

#[tokio::test]
async fn timer_waits_persist_across_restart_and_refuse_early_resume() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&waiting_workflow(json!({"mode":"time","seconds":3600})))
        .unwrap();
    let r = e.run("w", json!({"n":1})).await.unwrap();
    assert_eq!(r["status"], "waiting_timer");
    assert_eq!(r["nodes"]["before"]["output"], 2);
    assert_eq!(r["nodes"]["pause"]["status"], "waiting");
    let id = r["id"].as_str().unwrap().to_owned();
    let wait_id = r["wait"]["id"].as_str().unwrap().to_owned();
    assert!(r["wait"]["dueAt"].as_f64().unwrap() > nodin_core::now() + 3500.0);

    // The record on disk never holds the token, only its hash.
    let stored = e.run_record(&id).unwrap();
    assert!(stored.get("waitToken").is_none());
    let token = r["waitToken"].as_str().unwrap();
    assert!(!stored.to_string().contains(token));
    assert_eq!(stored["wait"]["tokenHash"].as_str().unwrap().len(), 64);

    drop(e);
    let e = Engine::open(state.path()).unwrap();
    assert_eq!(e.run_record(&id).unwrap()["status"], "waiting_timer");
    let err = e
        .resume_wait(&id, &wait_id, None, false)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("not due"), "{err}");
    assert!(e.resume_wait(&id, "other-wait", None, true).await.is_err());
    assert!(
        e.resume(&id, true).await.is_err(),
        "recovery cannot skip a wait"
    );

    let r = e.resume_wait(&id, &wait_id, None, true).await.unwrap();
    assert_eq!(r["status"], "succeeded", "{r}");
    // A timer passes its input through by default.
    assert_eq!(r["nodes"]["after"]["output"], json!({"got":2,"before":2}));
    assert_eq!(r["waits"][0]["early"], true);
    assert!(r.get("wait").is_none());
    // Single use.
    assert!(e.resume_wait(&id, &wait_id, None, true).await.is_err());
}

#[tokio::test]
async fn due_timer_waits_resume_without_early() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&waiting_workflow(json!({"mode":"time","seconds":0})))
        .unwrap();
    let r = e.run("w", json!({"n":1})).await.unwrap();
    let id = r["id"].as_str().unwrap();
    let r = e
        .resume_wait(
            id,
            r["wait"]["id"].as_str().unwrap(),
            Some(json!("payload")),
            false,
        )
        .await
        .unwrap();
    assert_eq!(r["nodes"]["after"]["output"]["got"], "payload");
}

#[tokio::test]
async fn event_waits_resume_once_by_token() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&waiting_workflow(
        json!({"mode":"event","event":"invoice.paid"}),
    ))
    .unwrap();
    let r = e.run("w", json!({"n":5})).await.unwrap();
    assert_eq!(r["status"], "waiting_event");
    assert_eq!(r["wait"]["event"], "invoice.paid");
    let token = r["waitToken"].as_str().unwrap().to_owned();
    assert_eq!(token.len(), 64);

    assert!(e
        .resume_wait_token("0".repeat(64).as_str(), None)
        .await
        .is_err());
    let r = e
        .resume_wait_token(&token, Some(json!({"amount":10})))
        .await
        .unwrap();
    assert_eq!(r["status"], "succeeded", "{r}");
    assert_eq!(r["nodes"]["after"]["output"]["got"], json!({"amount":10}));
    assert!(
        e.resume_wait_token(&token, None).await.is_err(),
        "tokens are single use"
    );
}

#[tokio::test]
async fn waiting_runs_can_be_cancelled_and_waits_are_validated() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&waiting_workflow(json!({"mode":"event","event":"x"})))
        .unwrap();
    let r = e.run("w", json!({"n":1})).await.unwrap();
    let id = r["id"].as_str().unwrap();
    e.cancel(id).unwrap();
    let rec = e.run_record(id).unwrap();
    assert_eq!(rec["status"], "cancelled");
    assert!(rec.get("wait").is_none());
    assert!(e
        .resume_wait_token(r["waitToken"].as_str().unwrap(), None)
        .await
        .is_err());

    for bad in [
        json!({"mode":"time"}),
        json!({"mode":"time","seconds":-1}),
        json!({"mode":"event"}),
        json!({"mode":"later"}),
    ] {
        // Refused when saved (schema) or, for values only known at run time, when reached.
        if e.save(&waiting_workflow(bad.clone())).is_ok() {
            let r = e.run("w", json!({"n":1})).await.unwrap();
            assert_eq!(r["status"], "failed", "{bad}");
            assert_eq!(r["nodes"]["pause"]["retryable"], false, "{bad}");
        }
    }
}

#[tokio::test]
async fn waits_inside_loops_and_subworkflows_resume_in_place() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let child: Workflow = serde_json::from_value(json!({
        "schemaVersion":1,"id":"child","name":"child","settings":{"expressionLanguage":2},
        "nodes":[
            {"id":"hold","type":"flow.wait","parameters":{"mode":"event","event":"go"}},
            {"id":"done","type":"data.set","parameters":{"value":"{{ \"child got \" + input }}"}}
        ],
        "connections":[{"from":"hold","to":"done"}]
    }))
    .unwrap();
    e.save(&child).unwrap();
    let parent: Workflow = serde_json::from_value(json!({
        "schemaVersion":1,"id":"parent","name":"parent","settings":{"expressionLanguage":2},
        "nodes":[
            {"id":"each","type":"flow.loop","parameters":{"items":[1,2]}},
            {"id":"call","type":"flow.subworkflow","parameters":{"workflow":"child"}}
        ],
        "connections":[{"from":"each","to":"call","port":"body"}]
    }))
    .unwrap();
    e.save(&parent).unwrap();
    let r = e.run("parent", json!(null)).await.unwrap();
    assert_eq!(r["status"], "waiting_event");
    assert_eq!(r["wait"]["scope"], "each[0]/call/");
    let r = e
        .resume_wait_token(r["waitToken"].as_str().unwrap(), Some(json!("a")))
        .await
        .unwrap();
    assert_eq!(r["status"], "waiting_event", "second iteration waits again");
    let r = e
        .resume_wait_token(r["waitToken"].as_str().unwrap(), Some(json!("b")))
        .await
        .unwrap();
    assert_eq!(r["status"], "succeeded", "{r}");
    assert_eq!(
        r["nodes"]["each"]["output"],
        json!(["child got a", "child got b"])
    );
    assert_eq!(r["waits"].as_array().unwrap().len(), 2);
}
