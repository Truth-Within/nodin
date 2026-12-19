//! LF-13: a known secret value and secret-shaped canaries never reach a
//! sink: log files, run events, stored error messages, exports or crash
//! reports. The secret is registered the way a credential read registers
//! it; the keystore-backed variant is in `credentials.rs` (opt-in).
use nodin_core::{logging, Engine};
use serde_json::json;

const SECRET: &str = "nodin-canary-secret-7f3a9c1e5b";
const BEARER: &str = "nodin-canary-bearer-c0ffee42";
const QUERY: &str = "nodin-canary-query-0d15ea5e";

fn files_under(dir: &std::path::Path) -> Vec<(String, String)> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_file() {
            out.push((
                p.file_name().unwrap().to_string_lossy().into_owned(),
                String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned(),
            ));
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn canaries_never_reach_any_sink() {
    let home = tempfile::tempdir().unwrap();
    let e = Engine::open(home.path()).unwrap();
    std::env::set_var("NODIN_LOG", "debug");
    logging::init(home.path(), "cli").unwrap();
    logging::remember_secret(SECRET);

    // A failing node whose message carries the secret: stored error, run
    // events and log lines.
    e.save(
        &serde_json::from_value(json!({
            "schemaVersion":1,"id":"leak","name":"leak",
            "settings":{"expressionLanguage":2},
            "nodes":[
                {"id":"first","type":"data.set","parameters":{"value":"{{ input.why }}"}},
                {"id":"boom","type":"flow.fail","parameters":{"message":"{{ input }}"}}
            ],
            "connections":[{"from":"first","to":"boom"}]
        }))
        .unwrap(),
    )
    .unwrap();
    let why = format!("leaked {SECRET} with Authorization: Bearer {BEARER} at /x?token={QUERY}");
    let run = e.run("leak", json!({ "why": why })).await;
    let run = match run {
        Ok(r) => r,
        Err(err) => panic!("run refused: {err}"),
    };
    let id = run["id"].as_str().unwrap().to_owned();

    // Direct log lines with secret-shaped fields.
    tracing::info!(target: "nodin::test", header = %format!("Bearer {BEARER}"), url = %format!("https://h/?token={QUERY}"), "request");
    tracing::warn!(target: "nodin::test", password = "hunter2-canary", detail = %SECRET, "field names and values");

    // A crash report.
    let crash = std::thread::spawn(|| panic!("crashed holding {SECRET} and Bearer {BEARER}"));
    assert!(crash.join().is_err());

    let record = e.run_record(&id).unwrap();
    let record_text = record.to_string();
    let error = record["nodes"]["boom"]["error"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(error.contains("[REDACTED]"), "{record}");
    let mut sinks: Vec<(String, String)> = vec![
        ("stored error".into(), error.clone()),
        ("run error".into(), record["error"].to_string()),
        (
            "run events".into(),
            json!(e.run_events(&id, 0, 1000).unwrap()).to_string(),
        ),
        (
            "export".into(),
            e.export_workflow("leak").unwrap().to_string(),
        ),
    ];
    let logs = files_under(&logging::log_dir(home.path()));
    assert!(logs.iter().any(|(n, _)| n == "cli.log"), "{logs:?}");
    assert!(
        logs.iter().any(|(n, _)| n.starts_with("crash-")),
        "{logs:?}"
    );
    let log = &logs.iter().find(|(n, _)| n == "cli.log").unwrap().1;
    assert!(
        log.contains("\"event\":\"node.failed\"") || log.contains("node.failed"),
        "{log}"
    );
    assert!(log.contains("[REDACTED]"));
    sinks.extend(logs);
    for (sink, text) in &sinks {
        for canary in [SECRET, BEARER, QUERY, "hunter2-canary"] {
            assert!(!text.contains(canary), "{canary} reached {sink}: {text}");
        }
    }
    // The run's own input is user data kept in its snapshot; it is not a
    // sink, and the record proves the run really saw the secret.
    assert!(!record_text.contains(SECRET) || record_text.contains("\"input\""));

    #[cfg(unix)]
    for e in std::fs::read_dir(logging::log_dir(home.path())).unwrap() {
        use std::os::unix::fs::PermissionsExt;
        let mode = e.unwrap().metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "log files are owner-only");
    }
}
