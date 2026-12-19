use std::process::Command;
#[test]
fn native_cli_persists_and_runs() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("wf.json");
    std::fs::write(&input,r#"{"schemaVersion":1,"id":"hello","name":"Hello","nodes":[{"id":"a","type":"data.set","parameters":{"value":42}}]}"#).unwrap();
    let call = |args: Vec<&str>| {
        Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    assert!(call(vec!["doctor"]).status.success());
    assert!(call(vec!["workflow", "import", input.to_str().unwrap()])
        .status
        .success());
    let result = call(vec!["workflow", "run", "hello"]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("succeeded"));
    assert!(String::from_utf8_lossy(&call(vec!["runs"]).stdout).contains("succeeded"));
    assert!(!call(vec!["workflow", "run", "absent"]).status.success());
}

#[test]
fn approval_cli_reports_execution_failure() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("approval.json");
    std::fs::write(&path,r#"{"schemaVersion":1,"id":"approval","name":"Approval","nodes":[{"id":"a","type":"flow.approval"},{"id":"b","type":"flow.fail"}],"connections":[{"from":"a","to":"b"}]}"#).unwrap();
    let call = |args: Vec<&str>| {
        Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    assert!(call(vec!["workflow", "import", path.to_str().unwrap()])
        .status
        .success());
    let paused = call(vec!["workflow", "run", "approval"]);
    assert_eq!(paused.status.code(), Some(2));
    let run: serde_json::Value = serde_json::from_slice(&paused.stdout).unwrap();
    let approved = call(vec!["runs", "approve", run["id"].as_str().unwrap()]);
    assert_eq!(approved.status.code(), Some(2));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&approved.stdout).unwrap()["status"],
        "failed"
    );
    assert!(call(vec!["engine", "stop"]).status.success());
}

#[test]
fn detached_native_service_schedules_and_stops() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("timer.json");
    std::fs::write(&path,r#"{"schemaVersion":1,"id":"timer","name":"Timer","nodes":[{"id":"a","type":"data.identity"}]}"#).unwrap();
    let call = |args: Vec<&str>| {
        Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    assert!(call(vec!["workflow", "import", path.to_str().unwrap()])
        .status
        .success());
    assert!(call(vec!["workflow", "schedule", "timer", "--every", "1"])
        .status
        .success());
    eprintln!("service lifecycle: launching detached engine");
    let started = call(vec!["up", "--detach"]);
    eprintln!("service lifecycle: launcher exited");
    let engine = nodin_core::Engine::open(dir.path()).unwrap();
    let mut completed = false;
    for _ in 0..100 {
        if !engine.runs().unwrap().is_empty() {
            completed = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    eprintln!("service lifecycle: checking duplicate launch");
    let duplicate = call(vec!["up", "--detach"]);
    eprintln!("service lifecycle: requesting stop");
    let stop = call(vec!["engine", "stop"]);
    let mut stopped = false;
    for _ in 0..100 {
        if engine.lock_service().is_ok() {
            stopped = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(
        started.status.success(),
        "{}",
        String::from_utf8_lossy(&started.stderr)
    );
    assert!(completed, "Scheduled execution did not persist");
    assert!(String::from_utf8_lossy(&duplicate.stdout).contains("already_running"));
    assert!(stop.status.success());
    assert!(stopped, "Service did not release its lock after stop");
}

#[test]
fn native_plugin_cli_lifecycle() {
    let dir = tempfile::tempdir().unwrap();
    let plugin = dir.path().join("plugin.json");
    let workflow = dir.path().join("workflow.json");
    std::fs::write(&plugin, r#"{"schemaVersion":1,"id":"sample","name":"Sample","version":"1.0.0","base":"data.set","parameters":{"value":42}}"#).unwrap();
    std::fs::write(&workflow, r#"{"schemaVersion":1,"id":"sample","name":"Sample","nodes":[{"id":"n","type":"plugin.sample"}]}"#).unwrap();
    let call = |args: Vec<&str>| {
        Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    assert!(call(vec!["plugins", "validate", plugin.to_str().unwrap()])
        .status
        .success());
    // DE-3: an unsigned manifest is refused unless trusted explicitly.
    let refused = call(vec!["plugins", "install", plugin.to_str().unwrap()]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("--allow-unsigned"));
    assert!(!call(vec!["plugins", "list"])
        .stdout
        .windows(8)
        .any(|w| w == b"\"sample\""));
    assert!(call(vec![
        "plugins",
        "install",
        plugin.to_str().unwrap(),
        "--allow-unsigned"
    ])
    .status
    .success());
    assert!(!call(vec![
        "plugins",
        "install",
        plugin.to_str().unwrap(),
        "--allow-unsigned"
    ])
    .status
    .success());
    assert!(call(vec!["workflow", "import", workflow.to_str().unwrap()])
        .status
        .success());
    assert!(call(vec!["workflow", "validate", "sample"])
        .status
        .success());
    let result = call(vec!["workflow", "run", "sample"]);
    assert!(result.status.success());
    let run: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(run["nodes"]["n"]["output"], 42);
    assert!(call(vec!["plugins", "remove", "sample"]).status.success());
    assert!(!call(vec!["workflow", "run", "sample"]).status.success());
}

#[test]
fn native_cli_cancels_waiting_execution() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cancel.json");
    std::fs::write(&path,r#"{"schemaVersion":1,"id":"cancel","name":"Cancel","nodes":[{"id":"gate","type":"flow.approval"}]}"#).unwrap();
    let call = |args: Vec<&str>| {
        Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    assert!(call(vec!["workflow", "import", path.to_str().unwrap()])
        .status
        .success());
    let waiting: serde_json::Value =
        serde_json::from_slice(&call(vec!["workflow", "run", "cancel"]).stdout).unwrap();
    let id = waiting["id"].as_str().unwrap();
    assert!(call(vec!["runs", "cancel", id]).status.success());
    let record: serde_json::Value =
        serde_json::from_slice(&call(vec!["runs", "get", id]).stdout).unwrap();
    assert_eq!(record["status"], "cancelled");
    assert!(!call(vec!["runs", "approve", id]).status.success());
}

#[test]
fn native_cli_scoped_file_access() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let file = state.path().join("files.json");
    std::fs::write(&file,r#"{"schemaVersion":1,"id":"files","name":"Files","nodes":[{"id":"f","type":"file.create","parameters":{"path":"report.txt","text":"Created by n3n"}}]}"#).unwrap();
    let call = |args: Vec<&str>| {
        Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(state.path())
            .args(args)
            .output()
            .unwrap()
    };
    assert!(call(vec!["workflow", "import", file.to_str().unwrap()])
        .status
        .success());
    assert!(!call(vec!["workflow", "run", "files"]).status.success());
    assert!(call(vec![
        "permissions",
        "grant-files",
        "files",
        folder.path().to_str().unwrap(),
        "--write"
    ])
    .status
    .success());
    assert!(call(vec!["workflow", "run", "files"]).status.success());
    assert_eq!(
        std::fs::read_to_string(folder.path().join("report.txt")).unwrap(),
        "Created by n3n"
    );
    assert!(call(vec!["permissions", "revoke-files", "files"])
        .status
        .success());
}

#[test]
fn http_permissions_are_available_across_cli_processes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("http.json");
    std::fs::write(&path, r#"{"schemaVersion":1,"id":"http","name":"HTTP","nodes":[{"id":"a","type":"http.request","parameters":{"url":"http://127.0.0.1:1/"}}]}"#).unwrap();
    let call = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    assert!(call(&["workflow", "import", path.to_str().unwrap()])
        .status
        .success());
    assert!(!call(&[
        "permissions",
        "grant-http",
        "http",
        "http://127.0.0.1:1/path"
    ])
    .status
    .success());
    assert!(call(&[
        "permissions",
        "grant-http",
        "http",
        "http://127.0.0.1:1",
        "--methods",
        "GET,HEAD"
    ])
    .status
    .success());
    let grants: serde_json::Value =
        serde_json::from_slice(&call(&["permissions", "http-list"]).stdout).unwrap();
    assert_eq!(grants[0]["methods"], serde_json::json!(["GET", "HEAD"]));
    assert!(call(&["permissions", "revoke-http", "http"])
        .status
        .success());
    let grants: serde_json::Value =
        serde_json::from_slice(&call(&["permissions", "http-list"]).stdout).unwrap();
    assert_eq!(grants, serde_json::json!([]));
}

#[test]
#[ignore = "Requires an unlocked native OS credential store"]
fn native_cli_secret_input_is_not_echoed() {
    use std::io::Write;
    use std::process::Stdio;
    let dir = tempfile::tempdir().unwrap();
    let secret = format!(
        "disposable-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_n3n"))
        .arg("--home")
        .arg(dir.path())
        .args(["credentials", "set", "cli-test", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(secret.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    let cleanup = Command::new(env!("CARGO_BIN_EXE_n3n"))
        .arg("--home")
        .arg(dir.path())
        .args(["credentials", "delete", "cli-test"])
        .output()
        .unwrap();
    assert!(result.status.success(), "Credential CLI storage failed");
    assert!(cleanup.status.success(), "Credential CLI cleanup failed");
    assert!(!String::from_utf8_lossy(&result.stdout).contains(&secret));
    assert!(!String::from_utf8_lossy(&result.stderr).contains(&secret));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&result.stdout).unwrap()["stored"],
        true
    );
}

#[test]
fn killed_cli_recovers_from_saved_checkpoint_without_repeating_completed_file() {
    use std::process::Stdio;
    let state = tempfile::tempdir().unwrap();
    let files = tempfile::tempdir().unwrap();
    let engine = nodin_core::Engine::open(state.path()).unwrap();
    let workflow: nodin_core::Workflow=serde_json::from_value(serde_json::json!({"schemaVersion":1,"id":"crash","name":"Crash recovery","nodes":[{"id":"create","type":"file.create","parameters":{"path":"once.txt","text":"completed before interruption"}},{"id":"delay","type":"flow.delay","parameters":{"seconds":0.8}},{"id":"end","type":"data.set","parameters":{"value":42}}],"connections":[{"from":"create","to":"delay"},{"from":"delay","to":"end"}]})).unwrap();
    engine.save(&workflow).unwrap();
    engine.grant_files("crash", files.path(), true).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_n3n"))
        .arg("--home")
        .arg(state.path())
        .args(["workflow", "run", "crash"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut checkpoint = None;
    for _ in 0..200 {
        if let Some(run) = engine.runs().unwrap().first() {
            if run["nodes"]["delay"]["status"] == "running" {
                checkpoint = Some(run.clone());
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = child.kill();
    child.wait().unwrap();
    let run = checkpoint.expect("Child must reach persisted delay checkpoint");
    let id = run["id"].as_str().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_n3n"))
        .arg("--home")
        .arg(state.path())
        .args(["runs", "resume", id, "--acknowledge-side-effects"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let resumed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(resumed["nodes"]["create"], run["nodes"]["create"]);
    assert_eq!(resumed["nodes"]["end"]["output"], 42);
    assert_eq!(resumed["recoveries"][0]["previousStatus"], "running");
    assert_eq!(
        std::fs::read_to_string(files.path().join("once.txt")).unwrap(),
        "completed before interruption"
    );
}

#[test]
fn workflow_delete_requires_confirmation_and_keeps_history() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("wf.json");
    std::fs::write(&input,r#"{"schemaVersion":1,"id":"temp","name":"Temp","nodes":[{"id":"a","type":"data.set","parameters":{"value":1}}]}"#).unwrap();
    let call = |args: Vec<&str>| {
        Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    assert!(call(vec!["workflow", "import", input.to_str().unwrap()])
        .status
        .success());
    let ran = call(vec!["workflow", "run", "temp"]);
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    assert!(call(vec!["workflow", "schedule", "temp", "--every", "60"])
        .status
        .success());
    let refused = call(vec!["workflow", "delete", "temp"]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("--yes"));
    assert!(String::from_utf8_lossy(&call(vec!["workflow", "list"]).stdout).contains("temp"));
    let deleted = call(vec!["workflow", "delete", "temp", "--yes"]);
    assert!(
        deleted.status.success(),
        "{}",
        String::from_utf8_lossy(&deleted.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&deleted.stdout).unwrap();
    assert_eq!(report["deleted"], true);
    assert_eq!(report["scheduleRemoved"], true);
    assert_eq!(report["runsRetained"], 1);
    assert_eq!(
        String::from_utf8_lossy(&call(vec!["workflow", "list"]).stdout).trim(),
        "[]"
    );
    assert!(String::from_utf8_lossy(&call(vec!["runs"]).stdout).contains("\"temp\""));
    assert!(!call(vec!["workflow", "delete", "temp", "--yes"])
        .status
        .success());
}

#[test]
fn several_grants_are_listed_revoked_by_id_and_audited() {
    let dir = tempfile::tempdir().unwrap();
    let inbox = tempfile::tempdir().unwrap();
    let outbox = tempfile::tempdir().unwrap();
    let path = dir.path().join("multi.json");
    std::fs::write(
        &path,
        r#"{"schemaVersion":1,"id":"multi","name":"Multi","nodes":[
        {"id":"r","type":"file.read","parameters":{"folder":"inbox","path":"a.txt"}},
        {"id":"w","type":"file.create","parameters":{"folder":"outbox","path":"b.txt","text":"x"}},
        {"id":"h","type":"http.request","parameters":{"url":"http://127.0.0.1:1/"}}]}"#,
    )
    .unwrap();
    let call = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    let json = |args: &[&str]| -> serde_json::Value {
        let out = call(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };
    json(&["workflow", "import", path.to_str().unwrap()]);
    json(&[
        "permissions",
        "grant-files",
        "multi",
        inbox.path().to_str().unwrap(),
        "--alias",
        "inbox",
    ]);
    let out = json(&[
        "permissions",
        "grant-files",
        "multi",
        outbox.path().to_str().unwrap(),
        "--alias",
        "outbox",
        "--write",
    ]);
    assert_eq!(out["capability"], "fs.write");
    json(&["permissions", "grant-http", "multi", "http://127.0.0.1:1"]);
    let grants = json(&["permissions", "grants", "multi"]);
    assert_eq!(grants.as_array().unwrap().len(), 3);
    assert!(grants
        .as_array()
        .unwrap()
        .iter()
        .all(|g| g["state"] == "valid"));
    let outbox_id = grants
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["alias"] == "outbox")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    json(&["permissions", "revoke", &outbox_id]);
    assert!(!call(&["permissions", "revoke", &outbox_id])
        .status
        .success());
    let folders = json(&["permissions", "list"]);
    assert_eq!(folders.as_array().unwrap().len(), 1);
    assert_eq!(folders[0]["alias"], "inbox");
    let audit = json(&["permissions", "audit", "--workflow", "multi"]);
    assert_eq!(audit[0]["action"], "grant.revoked");
    assert_eq!(audit[0]["actor"], "cli");
    json(&["permissions", "revoke-files", "multi", "--alias", "inbox"]);
    json(&[
        "permissions",
        "revoke-http",
        "multi",
        "--origin",
        "http://127.0.0.1:1",
    ]);
    assert_eq!(json(&["permissions", "grants"]), serde_json::json!([]));
}

#[test]
fn doctor_reports_integrity_schema_and_refuses_newer_databases() {
    let dir = tempfile::tempdir().unwrap();
    let call = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    let out = call(&["doctor"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["ok"], true);
    let checks = report["checks"].as_array().unwrap();
    let find = |name: &str| checks.iter().find(|c| c["check"] == name).unwrap().clone();
    assert_eq!(find("database_integrity")["status"], "pass");
    assert_eq!(
        find("schema_version")["detail"]["database"],
        nodin_core::SCHEMA_VERSION
    );
    // The credential store may be absent on CI runners: that is a warning, never a failure.
    assert_ne!(find("credential_store")["status"], "fail");
    rusqlite::Connection::open(dir.path().join("nodin-rust.sqlite"))
        .unwrap()
        .execute("INSERT INTO migrations VALUES(999)", [])
        .unwrap();
    let out = call(&["doctor"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("newer than this binary supports"));
}

#[test]
fn nodes_list_and_describe_come_from_the_registry() {
    let dir = tempfile::tempdir().unwrap();
    let call = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    let list = call(&["nodes", "list"]);
    assert!(list.status.success());
    let nodes: serde_json::Value = serde_json::from_slice(&list.stdout).unwrap();
    assert_eq!(nodes.as_array().unwrap().len(), 20);
    assert!(nodes[0].get("parameters").is_none());
    let http = call(&["nodes", "describe", "http.request@1"]);
    let http: serde_json::Value = serde_json::from_slice(&http.stdout).unwrap();
    assert_eq!(
        http["capabilities"],
        serde_json::json!(["net.http", "credential.use"])
    );
    assert_eq!(http["parameters"]["properties"]["url"]["type"], "string");
    assert!(!call(&["nodes", "describe", "http.request@2"])
        .status
        .success());
}

#[test]
fn publisher_keygen_sign_trust_install_and_revoke() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let call = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(&home)
            .args(args)
            .output()
            .unwrap()
    };
    let json = |o: std::process::Output| -> serde_json::Value {
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        serde_json::from_slice(&o.stdout).unwrap()
    };
    let key = dir.path().join("publisher.key");
    let manifest = dir.path().join("manifest.json");
    let package = dir.path().join("greet.nodin-plugin.json");
    std::fs::write(&manifest, r#"{"schemaVersion":2,"id":"greet","name":"Greeting","version":"1.0.0","base":"data.set","parameters":{"value":"hi"},"publisher":"Example"}"#).unwrap();
    let generated = json(call(&["plugins", "keygen", "--out", key.to_str().unwrap()]));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&key).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    // Never overwrites a key file.
    assert!(
        !call(&["plugins", "keygen", "--out", key.to_str().unwrap()])
            .status
            .success()
    );
    json(call(&[
        "plugins",
        "sign",
        manifest.to_str().unwrap(),
        "--key",
        key.to_str().unwrap(),
        "--out",
        package.to_str().unwrap(),
    ]));
    // Untrusted key: refused.
    assert!(!call(&["plugins", "install", package.to_str().unwrap()])
        .status
        .success());
    let public = generated["publicKey"].as_str().unwrap();
    json(call(&["trust", "add", "Example", public]));
    assert_eq!(
        json(call(&["trust", "list"]))[0]["keyId"],
        generated["keyId"]
    );
    assert_eq!(
        json(call(&["plugins", "install", package.to_str().unwrap()]))["trust"],
        "signed"
    );
    json(call(&["plugins", "revoke", "greet", "--reason", "test"]));
    assert_eq!(json(call(&["plugins", "list"]))[0]["trust"], "revoked");
    assert_eq!(json(call(&["plugins", "revocations"]))[0]["reason"], "test");
}

#[test]
fn expr_eval_is_pure_and_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let call = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    let ok = call(&[
        "expr",
        "eval",
        "len(input.items) * 2",
        "--input",
        r#"{"items":[1,2,3]}"#,
    ]);
    assert!(ok.status.success());
    let v: serde_json::Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(v["value"], 6);
    let strict = call(&["expr", "eval", "input.missing", "--strict"]);
    assert!(!strict.status.success());
    assert!(!call(&["expr", "eval", "readFile(\"/etc/passwd\")"])
        .status
        .success());
    assert!(!call(&["expr", "eval", "1", "--language", "3"])
        .status
        .success());
}

#[test]
fn waits_resume_from_the_cli() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wait.json");
    std::fs::write(&path, r#"{"schemaVersion":1,"id":"wait","name":"Wait","settings":{"expressionLanguage":2},"nodes":[{"id":"t","type":"flow.wait","parameters":{"mode":"time","seconds":3600}},{"id":"e","type":"flow.wait","parameters":{"mode":"event","event":"go"}},{"id":"out","type":"data.set","parameters":{"value":"{{ \"got \" + input }}"}}],"connections":[{"from":"t","to":"e"},{"from":"e","to":"out"}]}"#).unwrap();
    let call = |args: &[&str], stdin: Option<&str>| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_n3n"))
            .arg("--home")
            .arg(dir.path())
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(text) = stdin {
            use std::io::Write;
            child
                .stdin
                .take()
                .unwrap()
                .write_all(text.as_bytes())
                .unwrap();
        }
        child.wait_with_output().unwrap()
    };
    assert!(call(&["workflow", "import", path.to_str().unwrap()], None)
        .status
        .success());
    let paused = call(&["workflow", "run", "wait"], None);
    let run: serde_json::Value = serde_json::from_slice(&paused.stdout).unwrap();
    assert_eq!(run["status"], "waiting_timer");
    let id = run["id"].as_str().unwrap();
    let wait_id = run["wait"]["id"].as_str().unwrap();
    // Not due yet: refused without --early.
    assert!(!call(&["runs", "resume-wait", id, wait_id], None)
        .status
        .success());
    let resumed = call(&["runs", "resume-wait", id, wait_id, "--early"], None);
    assert!(resumed.status.success());
    let run: serde_json::Value = serde_json::from_slice(&resumed.stdout).unwrap();
    assert_eq!(run["status"], "waiting_event");
    let token = run["waitToken"].as_str().unwrap().to_owned();
    let done = call(
        &["runs", "resume-token", "--payload", "\"ok\""],
        Some(&token),
    );
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    let run: serde_json::Value = serde_json::from_slice(&done.stdout).unwrap();
    assert_eq!(run["status"], "succeeded");
    assert_eq!(run["nodes"]["out"]["output"], "got ok");
    assert!(!call(&["runs", "resume-token"], Some(&token))
        .status
        .success());
}
