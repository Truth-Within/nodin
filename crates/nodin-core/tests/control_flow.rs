//! Milestone D control flow: conditions, switch, loops, merge, error ports,
//! retry classification, node timeouts, sub-workflows, variables and the
//! workflow error handler. Each family has a success and a failure path.
use nodin_core::{Engine, Workflow};
use serde_json::{json, Value};

fn wf(id: &str, nodes: Value, connections: Value) -> Workflow {
    serde_json::from_value(json!({
        "schemaVersion": 1, "id": id, "name": id, "nodes": nodes,
        "connections": connections, "settings": {"expressionLanguage": 2}
    }))
    .unwrap()
}

fn engine() -> (tempfile::TempDir, Engine) {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    (state, e)
}

async fn run(e: &Engine, w: &Workflow, input: Value) -> Value {
    e.save(w).unwrap();
    e.run(&w.id, input).await.unwrap()
}

#[tokio::test]
async fn condition_groups_route_true_or_false() {
    let (_s, e) = engine();
    let w = wf(
        "if",
        json!([
            {"id":"check","type":"logic.if@2","parameters":{"combinator":"and","conditions":[
                {"left":"{{input.age}}","operator":"gte","right":18},
                {"combinator":"or","conditions":[
                    {"left":"{{input.country}}","operator":"in","right":["NO","SE"]},
                    {"expression":"{{ input.vip == true }}"}
                ]}
            ]}},
            {"id":"yes","type":"data.set","parameters":{"value":"{{ \"welcome \" + input.name }}"}},
            {"id":"no","type":"data.set","parameters":{"value":"denied"}},
            {"id":"result","type":"data.identity"}
        ]),
        json!([
            {"from":"check","to":"yes","port":"true"},
            {"from":"check","to":"no","port":"false"},
            {"from":"check","to":"result","port":"out"}
        ]),
    );
    let r = run(&e, &w, json!({"name":"Ada","age":36,"country":"NO"})).await;
    assert_eq!(r["status"], "succeeded", "{r}");
    assert_eq!(r["nodes"]["yes"]["output"], "welcome Ada");
    assert_eq!(r["nodes"]["no"]["status"], "skipped");
    assert_eq!(r["nodes"]["result"]["output"]["port"], "true");

    let r = run(&e, &w, json!({"name":"Bo","age":15,"vip":true})).await;
    assert_eq!(r["nodes"]["yes"]["status"], "skipped");
    assert_eq!(r["nodes"]["no"]["output"], "denied");

    // Failure path: an operator that cannot compare is a permanent node error.
    let r = run(&e, &w, json!({"name":"C","age":"old"})).await;
    assert_eq!(r["status"], "failed");
    assert_eq!(r["nodes"]["check"]["retryable"], false);

    // Unknown operators are refused when the workflow is saved.
    let mut bad = w.clone();
    bad.nodes[0].parameters =
        json!({"conditions":[{"left":1,"operator":"approximately","right":1}]});
    assert!(e.save(&bad).unwrap_err().to_string().contains("conditions"));
}

#[tokio::test]
async fn legacy_if_and_language_one_workflows_are_unchanged() {
    let (_s, e) = engine();
    let mut w = wf(
        "legacy",
        json!([
            {"id":"if","type":"logic.if","parameters":{"left":"{{input.x}}","equals":1}},
            {"id":"t","type":"data.set","parameters":{"value":"{{input.value}}"}},
            {"id":"f","type":"data.set","parameters":{"value":"Hello {{input.x}}"}}
        ]),
        json!([{"from":"if","to":"t","port":"true"},{"from":"if","to":"f","port":"false"}]),
    );
    w.settings = json!({});
    let r = run(&e, &w, json!({"x":1})).await;
    assert_eq!(r["expressionLanguage"], 1);
    // logic.if@1 passes its whole result object ({condition, value}) down the matching branch.
    assert_eq!(r["nodes"]["t"]["output"], json!({"x":1}));
    let r = run(&e, &w, json!({"x":2})).await;
    // Language 1 does not interpolate.
    assert_eq!(r["nodes"]["f"]["output"], "Hello {{input.x}}");
}

#[tokio::test]
async fn switch_routes_by_value_condition_or_fallback() {
    let (_s, e) = engine();
    let w = wf(
        "switch",
        json!([
            {"id":"s","type":"logic.switch","parameters":{"value":"{{input.kind}}","cases":[
                {"port":"invoice","equals":"invoice"},
                {"port":"big","condition":{"left":"{{input.amount}}","operator":"gt","right":1000}}
            ],"fallback":"other"}},
            {"id":"inv","type":"data.set","parameters":{"value":"inv"}},
            {"id":"big","type":"data.set","parameters":{"value":"big"}},
            {"id":"other","type":"data.identity"}
        ]),
        json!([
            {"from":"s","to":"inv","port":"invoice"},
            {"from":"s","to":"big","port":"big"},
            {"from":"s","to":"other","port":"other"}
        ]),
    );
    let r = run(&e, &w, json!({"kind":"invoice","amount":5})).await;
    assert_eq!(r["nodes"]["inv"]["output"], "inv");
    assert_eq!(r["nodes"]["big"]["status"], "skipped");
    let r = run(&e, &w, json!({"kind":"order","amount":5000})).await;
    assert_eq!(r["nodes"]["big"]["output"], "big");
    let r = run(&e, &w, json!({"kind":"order","amount":1})).await;
    assert_eq!(
        r["nodes"]["other"]["output"],
        json!({"kind":"order","amount":1})
    );

    // Failure paths: connections to undeclared outputs and clashing case names.
    let mut bad = w.clone();
    bad.connections[0].port = "nowhere".into();
    assert!(e
        .save(&bad)
        .unwrap_err()
        .to_string()
        .contains("no output named nowhere"));
    let mut bad = w.clone();
    bad.nodes[0].parameters["cases"][1]["port"] = json!("invoice");
    assert!(e.save(&bad).unwrap_err().to_string().contains("distinct"));
    let mut bad = w.clone();
    bad.connections[0].port = "true".into();
    assert!(e
        .save(&bad)
        .unwrap_err()
        .to_string()
        .contains("Conditional ports require a logic.if source"));
}

#[tokio::test]
async fn loops_run_their_body_per_item_and_send_results_to_done() {
    let (_s, e) = engine();
    let w = wf(
        "loop",
        json!([
            {"id":"each","type":"flow.loop","parameters":{"items":"{{input.items}}"}},
            {"id":"double","type":"data.set","parameters":{"value":"{{ item * 2 + index }}"}},
            {"id":"count","type":"data.setVariable","parameters":{"name":"seen","value":"{{ (vars.seen ?? 0) + 1 }}"}},
            {"id":"after","type":"data.set","parameters":{"value":{"results":"{{input}}","seen":"{{vars.seen}}"}}}
        ]),
        json!([
            {"from":"each","to":"double","port":"body"},
            {"from":"double","to":"count"},
            {"from":"each","to":"after","port":"done"}
        ]),
    );
    let r = run(&e, &w, json!({"items":[1,2,3]})).await;
    assert_eq!(r["status"], "succeeded", "{r}");
    // One terminal body node: each iteration's result is its output (here the variable).
    assert_eq!(r["nodes"]["each"]["output"], json!([1, 2, 3]));
    assert_eq!(r["nodes"]["after"]["output"]["seen"], 3);
    assert_eq!(r["vars"]["seen"], 3);
    assert!(
        r["nodes"].get("double").is_none(),
        "body records live in the loop frame"
    );

    // Failure path: more items than the iteration limit.
    let mut limited = w.clone();
    limited.nodes[0].parameters["maxIterations"] = json!(2);
    let r = run(&e, &limited, json!({"items":[1,2,3]})).await;
    assert_eq!(r["status"], "failed");
    assert!(r["error"]
        .as_str()
        .unwrap()
        .contains("iteration limit of 2"));

    // Failure path: a body node also fed from outside the loop is refused.
    let mut open = w.clone();
    open.connections
        .push(serde_json::from_value(json!({"from":"after","to":"count"})).unwrap());
    assert!(e.save(&open).is_err());
}

#[tokio::test]
async fn approvals_inside_loops_are_scoped_per_iteration() {
    let (_s, e) = engine();
    let w = wf(
        "approve-each",
        json!([
            {"id":"each","type":"flow.loop","parameters":{"items":["a","b"]}},
            {"id":"gate","type":"flow.approval"},
            {"id":"use","type":"data.set","parameters":{"value":"{{ upper(item) }}"}}
        ]),
        json!([{"from":"each","to":"gate","port":"body"},{"from":"gate","to":"use"}]),
    );
    let r = run(&e, &w, json!(null)).await;
    assert_eq!(r["status"], "waiting_approval");
    assert_eq!(r["waitingScope"], "each[0]/");
    let id = r["id"].as_str().unwrap().to_owned();
    let r = e.approve(&id).await.unwrap();
    assert_eq!(
        r["status"], "waiting_approval",
        "second iteration needs its own approval"
    );
    assert_eq!(r["waitingScope"], "each[1]/");
    let r = e.approve(&id).await.unwrap();
    assert_eq!(r["status"], "succeeded", "{r}");
    assert_eq!(r["nodes"]["each"]["output"], json!(["A", "B"]));
    assert_eq!(r["approvals"].as_array().unwrap().len(), 2);
    assert!(r.get("waitingScope").is_none());
}

#[tokio::test]
async fn merge_modes_combine_live_inputs() {
    let (_s, e) = engine();
    let cases = [
        ("append", json!([1, 2, 3])),
        ("waitAll", json!({"a":[1,2],"b":3})),
        ("first", json!([1, 2])),
    ];
    for (mode, expected) in cases {
        let w = wf(
            "merge",
            json!([
                {"id":"a","type":"data.set","parameters":{"value":[1,2]}},
                {"id":"b","type":"data.set","parameters":{"value":3}},
                {"id":"m","type":"flow.merge","parameters":{"mode":mode}}
            ]),
            json!([{"from":"a","to":"m"},{"from":"b","to":"m"}]),
        );
        let r = run(&e, &w, json!(null)).await;
        assert_eq!(r["nodes"]["m"]["output"], expected, "{mode}");
    }
    let w = wf(
        "join",
        json!([
            {"id":"users","type":"data.set","parameters":{"value":[{"id":1,"name":"Ada"},{"id":2,"name":"Bo"}]}},
            {"id":"scores","type":"data.set","parameters":{"value":[{"id":2,"score":9},{"id":1,"score":7}]}},
            {"id":"m","type":"flow.merge","parameters":{"mode":"byKey","key":"id"}}
        ]),
        json!([{"from":"users","to":"m"},{"from":"scores","to":"m"}]),
    );
    let r = run(&e, &w, json!(null)).await;
    assert_eq!(
        r["nodes"]["m"]["output"],
        json!([{"id":1,"name":"Ada","score":7},{"id":2,"name":"Bo","score":9}])
    );
    // Failure path: byKey with items lacking the key.
    let mut bad = w.clone();
    bad.nodes[1].parameters["value"] = json!([{"other":1}]);
    let r = run(&e, &bad, json!(null)).await;
    assert_eq!(r["status"], "failed");
    assert!(r["error"].as_str().unwrap().contains("no 'id' value"));

    // A merge after a condition receives only the live branch.
    let w = wf(
        "branches",
        json!([
            {"id":"if","type":"logic.if@2","parameters":{"left":"{{input}}","operator":"equals","right":1}},
            {"id":"t","type":"data.set","parameters":{"value":"T"}},
            {"id":"f","type":"data.set","parameters":{"value":"F"}},
            {"id":"m","type":"flow.merge","parameters":{"mode":"first"}}
        ]),
        json!([
            {"from":"if","to":"t","port":"true"},{"from":"if","to":"f","port":"false"},
            {"from":"t","to":"m"},{"from":"f","to":"m"}
        ]),
    );
    assert_eq!(run(&e, &w, json!(2)).await["nodes"]["m"]["output"], "F");
}

#[tokio::test]
async fn error_ports_handle_failures_and_the_run_continues() {
    let (_s, e) = engine();
    let w = wf(
        "errors",
        json!([
            {"id":"boom","type":"flow.fail","parameters":{"message":"bad input","retryable":false}},
            {"id":"handle","type":"data.set","parameters":{"value":"{{ \"handled: \" + input.error }}"}},
            {"id":"next","type":"data.set","parameters":{"value":"never"}}
        ]),
        json!([{"from":"boom","to":"handle","port":"error"},{"from":"boom","to":"next"}]),
    );
    let r = run(&e, &w, json!(null)).await;
    assert_eq!(r["status"], "succeeded", "{r}");
    assert_eq!(r["nodes"]["boom"]["status"], "failed");
    assert_eq!(r["nodes"]["boom"]["handled"], true);
    assert_eq!(r["nodes"]["boom"]["retryable"], false);
    assert_eq!(r["nodes"]["handle"]["output"], "handled: bad input");
    assert_eq!(r["nodes"]["next"]["status"], "skipped");

    // Without an error connection the failure fails the run.
    let mut unhandled = w.clone();
    unhandled.connections.remove(0);
    let r = run(&e, &unhandled, json!(null)).await;
    assert_eq!(r["status"], "failed");
    assert_eq!(r["error"], "bad input");
}

#[tokio::test]
async fn permanent_errors_are_not_retried_and_transient_ones_are() {
    let (_s, e) = engine();
    let w: Workflow = serde_json::from_value(json!({
        "schemaVersion":1,"id":"retry","name":"retry","settings":{"expressionLanguage":2},
        "nodes":[
            {"id":"transient","type":"flow.fail","parameters":{"message":"try again"},"retry":{"attempts":3,"backoff":0}},
            {"id":"permanent","type":"flow.fail","parameters":{"message":"no","retryable":false},"retry":{"attempts":3,"backoff":0}},
            {"id":"invalid","type":"data.map","parameters":{"items":"{{input}}"},"retry":{"attempts":3,"backoff":0}},
            {"id":"h","type":"data.identity"}
        ],
        "connections":[
            {"from":"transient","to":"h","port":"error"},
            {"from":"permanent","to":"h","port":"error"},
            {"from":"invalid","to":"h","port":"error"}
        ]
    }))
    .unwrap();
    let r = run(&e, &w, json!("not a list")).await;
    assert_eq!(r["nodes"]["transient"]["retryable"], true);
    assert_eq!(r["nodes"]["permanent"]["retryable"], false);
    assert_eq!(r["nodes"]["invalid"]["retryable"], false);
    // The error input of h is a list of the three error envelopes.
    let errors = r["nodes"]["h"]["output"].as_array().unwrap().clone();
    assert_eq!(errors.len(), 3);
    assert!(errors
        .iter()
        .all(|x| x["node"].is_string() && x["error"].is_string()));
}

#[tokio::test]
async fn node_timeouts_fail_only_that_node() {
    let (_s, e) = engine();
    let w: Workflow = serde_json::from_value(json!({
        "schemaVersion":1,"id":"slow","name":"slow",
        "nodes":[
            {"id":"wait","type":"flow.delay","parameters":{"seconds":5},"timeout":0.05},
            {"id":"fallback","type":"data.set","parameters":{"value":"timed out"}}
        ],
        "connections":[{"from":"wait","to":"fallback","port":"error"}]
    }))
    .unwrap();
    let started = std::time::Instant::now();
    let r = run(&e, &w, json!(null)).await;
    assert!(started.elapsed().as_secs_f64() < 2.0);
    assert_eq!(r["status"], "succeeded");
    assert!(r["nodes"]["wait"]["error"]
        .as_str()
        .unwrap()
        .contains("timed out"));
    assert_eq!(r["nodes"]["fallback"]["output"], "timed out");

    let mut bad = w.clone();
    bad.nodes[0].timeout = Some(0.0);
    assert!(e.save(&bad).unwrap_err().to_string().contains("timeout"));
}

#[tokio::test]
async fn subworkflows_run_a_pinned_version_and_refuse_recursion() {
    let (_s, e) = engine();
    let child = wf(
        "child",
        json!([{"id":"greet","type":"data.set","parameters":{"value":"{{ \"hi \" + input.name }}"}}]),
        json!([]),
    );
    e.save(&child).unwrap();
    let parent = wf(
        "parent",
        json!([
            {"id":"call","type":"flow.subworkflow","parameters":{"workflow":"child","input":{"name":"{{input}}"}}},
            {"id":"after","type":"data.set","parameters":{"value":"{{ upper(input) }}"}}
        ]),
        json!([{"from":"call","to":"after"}]),
    );
    let r = run(&e, &parent, json!("ada")).await;
    assert_eq!(r["status"], "succeeded", "{r}");
    assert_eq!(r["nodes"]["call"]["output"], "hi ada");
    assert_eq!(r["nodes"]["call"]["version"], 1);
    assert_eq!(
        r["nodes"]["call"]["child"]["nodes"]["greet"]["output"],
        "hi ada"
    );
    assert_eq!(
        r["nodes"]["call"]["child"]["nodeTypes"]["greet"],
        "data.set@1"
    );
    assert_eq!(r["nodes"]["after"]["output"], "HI ADA");

    // An explicit version pin keeps using that version after the child changes.
    let mut v2 = child.clone();
    v2.nodes[0].parameters["value"] = json!("changed");
    e.save(&v2).unwrap();
    let mut pinned = parent.clone();
    pinned.nodes[0].parameters["version"] = json!(1);
    assert_eq!(
        run(&e, &pinned, json!("bo")).await["nodes"]["call"]["output"],
        "hi bo"
    );
    assert_eq!(
        run(&e, &parent, json!("bo")).await["nodes"]["call"]["output"],
        "changed"
    );

    // Failure paths: recursion and a missing workflow are permanent errors.
    let recursive = wf(
        "loopy",
        json!([{"id":"again","type":"flow.subworkflow","parameters":{"workflow":"loopy"}}]),
        json!([]),
    );
    let r = run(&e, &recursive, json!(null)).await;
    assert_eq!(r["status"], "failed");
    assert!(r["error"].as_str().unwrap().contains("recursion"), "{r}");
    let missing = wf(
        "missing",
        json!([{"id":"call","type":"flow.subworkflow","parameters":{"workflow":"nope"}}]),
        json!([]),
    );
    let r = run(&e, &missing, json!(null)).await;
    assert_eq!(r["status"], "failed");
    assert_eq!(r["nodes"]["call"]["retryable"], false);
}

#[tokio::test]
async fn subworkflows_use_their_own_grants() {
    let (_s, e) = engine();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("secret.txt"), "s").unwrap();
    let child = wf(
        "reader",
        json!([{"id":"read","type":"file.read","parameters":{"path":"secret.txt"}}]),
        json!([]),
    );
    e.save(&child).unwrap();
    let parent = wf(
        "caller",
        json!([{"id":"call","type":"flow.subworkflow","parameters":{"workflow":"reader"}}]),
        json!([]),
    );
    e.save(&parent).unwrap();
    // A grant to the parent does not widen what the child may do.
    e.grant_files("caller", folder.path(), false).unwrap();
    assert_eq!(
        e.run("caller", json!(null)).await.unwrap()["status"],
        "failed"
    );
    e.grant_files("reader", folder.path(), false).unwrap();
    let r = e.run("caller", json!(null)).await.unwrap();
    assert_eq!(r["status"], "succeeded", "{r}");
    assert_eq!(r["nodes"]["call"]["output"]["text"], "s");
}

#[tokio::test]
async fn variables_are_bounded_and_named_safely() {
    let (_s, e) = engine();
    let w = wf(
        "vars",
        json!([
            {"id":"set","type":"data.setVariable","parameters":{"name":"total","value":"{{ sum(input) }}"}},
            {"id":"use","type":"data.set","parameters":{"value":"{{ vars.total * 2 }}"}}
        ]),
        json!([{"from":"set","to":"use"}]),
    );
    let r = run(&e, &w, json!([1, 2, 3])).await;
    assert_eq!(r["nodes"]["use"]["output"], 12);
    let mut bad = w.clone();
    bad.nodes[0].parameters["name"] = json!("not ok");
    let r = run(&e, &bad, json!([1])).await;
    assert_eq!(r["status"], "failed");
    assert!(r["error"].as_str().unwrap().contains("variable name"));
}

#[tokio::test]
async fn failed_runs_start_the_error_workflow_once() {
    let (_s, e) = engine();
    let handler = wf(
        "on-error",
        json!([{"id":"note","type":"data.set","parameters":{"value":"{{ input.run.error + \" @ \" + input.failedNode }}"}}]),
        json!([]),
    );
    e.save(&handler).unwrap();
    let mut w = wf(
        "fragile",
        json!([{"id":"x","type":"flow.fail","parameters":{"message":"broken"}}]),
        json!([]),
    );
    w.settings["errorWorkflow"] = json!("on-error");
    let r = run(&e, &w, json!(null)).await;
    assert_eq!(r["status"], "failed");
    assert_eq!(r["errorHandler"]["status"], "succeeded", "{r}");
    let handled = e
        .run_record(r["errorHandler"]["run"].as_str().unwrap())
        .unwrap();
    assert_eq!(handled["nodes"]["note"]["output"], "broken @ x");
    assert_eq!(handled["errorHandlerFor"], r["id"]);

    // A succeeding run does not start the handler; a self-reference is refused.
    w.nodes[0] = serde_json::from_value(json!({"id":"x","type":"data.identity"})).unwrap();
    assert!(run(&e, &w, json!(1)).await.get("errorHandler").is_none());
    w.settings["errorWorkflow"] = json!("fragile");
    assert!(e.save(&w).is_err());
}

#[tokio::test]
async fn a_failed_loop_resumes_from_the_failed_iteration() {
    let (state, e) = engine();
    let folder = tempfile::tempdir().unwrap();
    for i in 0..2 {
        std::fs::write(folder.path().join(format!("in-{i}.txt")), format!("v{i}")).unwrap();
    }
    let w = wf(
        "batch",
        json!([
            {"id":"each","type":"flow.loop","parameters":{"items":[0,1,2,3]}},
            // Creating is not idempotent: re-running a finished step would fail.
            {"id":"mark","type":"file.create","parameters":{"path":"out-{{item}}.txt","text":"done"}},
            {"id":"read","type":"file.read","parameters":{"path":"in-{{item}}.txt"}}
        ]),
        json!([{"from":"each","to":"mark","port":"body"},{"from":"mark","to":"read"}]),
    );
    e.save(&w).unwrap();
    e.grant_files("batch", folder.path(), true).unwrap();
    let r = e.run("batch", json!(null)).await.unwrap();
    assert_eq!(r["status"], "failed");
    assert!(r["error"].as_str().unwrap().contains("iteration 2"), "{r}");
    assert_eq!(
        r["nodes"]["each"]["iterations"].as_array().unwrap().len(),
        2
    );
    assert_eq!(r["nodes"]["each"]["frame"]["index"], 2);
    let id = r["id"].as_str().unwrap().to_owned();

    // Fix the input and resume in a fresh engine (as after a restart).
    for i in 2..4 {
        std::fs::write(folder.path().join(format!("in-{i}.txt")), format!("v{i}")).unwrap();
    }
    drop(e);
    let e = Engine::open(state.path()).unwrap();
    let r = e.resume(&id, true).await.unwrap();
    assert_eq!(r["status"], "succeeded", "{r}");
    let texts: Vec<_> = r["nodes"]["each"]["output"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["text"].clone())
        .collect();
    assert_eq!(texts, [json!("v0"), json!("v1"), json!("v2"), json!("v3")]);
    for i in 0..4 {
        assert!(folder.path().join(format!("out-{i}.txt")).exists());
    }
}

#[tokio::test]
async fn loop_results_kept_in_the_record_are_bounded() {
    let (_s, e) = engine();
    // Each iteration keeps a ~1 MiB result; 17 of them exceed the 16 MiB bound.
    let w = wf(
        "big-loop",
        json!([
            {"id":"each","type":"flow.loop","parameters":{"items":"{{ range(40) }}"}},
            {"id":"blob","type":"data.set","parameters":{"value":"x".repeat(1024 * 1024)}}
        ]),
        json!([{"from":"each","to":"blob","port":"body"}]),
    );
    let r = run(&e, &w, json!(null)).await;
    assert_eq!(r["status"], "failed");
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("exceed 16 MiB at iteration 15"),
        "{}",
        r["error"]
    );
    assert_eq!(r["nodes"]["each"]["retryable"], false);
}
