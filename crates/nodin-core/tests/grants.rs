//! Capability-bound grants (ADR-005), migration 7, the schema-version gate
//! (ADR-013) and the append-only audit log.
use nodin_core::{Engine, Workflow, SCHEMA_VERSION};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::Path;

fn workflow(nodes: Value) -> Workflow {
    serde_json::from_value(json!({"schemaVersion":1,"id":"w","name":"W","nodes":nodes})).unwrap()
}
fn reader(path: &str) -> Value {
    json!({"id":"read","type":"file.read","parameters":{"path":path},"position":{"x":0,"y":0}})
}
fn db(root: &Path) -> Connection {
    Connection::open(root.join("nodin-rust.sqlite")).unwrap()
}
async fn status(e: &Engine) -> Value {
    e.run("w", Value::Null).await.unwrap()
}

#[tokio::test]
async fn presentation_edits_keep_grants_and_access_edits_invalidate_them() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.txt"), "A").unwrap();
    std::fs::write(folder.path().join("b.txt"), "B").unwrap();
    let e = Engine::open(state.path()).unwrap();
    let mut w = workflow(json!([reader("a.txt")]));
    e.save(&w).unwrap();
    e.grant_files("w", folder.path(), false).unwrap();
    assert_eq!(status(&e).await["status"], "succeeded");

    // The defect found by the audit probe: moving a node used to invalidate the grant.
    w.nodes[0].position = json!({"x": 420, "y": 99});
    w.name = "Renamed".into();
    w.nodes[0].retry.attempts = 3;
    w.nodes[0]
        .extra
        .insert("note".into(), json!("presentation only"));
    e.save(&w).unwrap();
    assert_eq!(e.file_grants().unwrap()[0]["state"], "valid");
    assert_eq!(status(&e).await["status"], "succeeded");

    // Changing the path is an access change.
    w.nodes[0].parameters["path"] = json!("b.txt");
    e.save(&w).unwrap();
    assert_eq!(e.file_grants().unwrap()[0]["state"], "invalid");
    let run = status(&e).await;
    assert_eq!(run["status"], "failed");
    assert!(run["error"].as_str().unwrap().contains("stale"), "{run}");

    // Reverting the access change restores the approved uses.
    w.nodes[0].parameters["path"] = json!("a.txt");
    e.save(&w).unwrap();
    assert_eq!(e.file_grants().unwrap()[0]["state"], "valid");
    assert_eq!(status(&e).await["status"], "succeeded");

    // A new node using the grant is a new capability use.
    let mut more = w.clone();
    more.nodes.push(
        serde_json::from_value(json!({"id":"second","type":"file.list","parameters":{"path":"."}}))
            .unwrap(),
    );
    e.save(&more).unwrap();
    assert_eq!(e.file_grants().unwrap()[0]["state"], "invalid");

    // Removing uses narrows access: the grant re-binds automatically.
    e.save(&w).unwrap();
    assert_eq!(e.file_grants().unwrap()[0]["state"], "valid");
    let actions: Vec<Value> = e
        .audit_events(Some("w"), 100)
        .unwrap()
        .into_iter()
        .map(|a| a["action"].clone())
        .collect();
    for expected in ["grant.created", "grant.invalidated", "grant.revalidated"] {
        assert!(
            actions.contains(&json!(expected)),
            "{expected} missing from {actions:?}"
        );
    }
}

#[tokio::test]
async fn removing_a_use_narrows_the_grant_without_review() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.txt"), "A").unwrap();
    let e = Engine::open(state.path()).unwrap();
    let two = workflow(
        json!([reader("a.txt"), {"id":"list","type":"file.list","parameters":{"path":"."}}]),
    );
    e.save(&two).unwrap();
    e.grant_files("w", folder.path(), false).unwrap();
    let one = workflow(json!([reader("a.txt")]));
    e.save(&one).unwrap();
    let grant = &e.grants(Some("w")).unwrap()[0];
    assert_eq!(grant["state"], "valid");
    assert_eq!(grant["uses"], 1);
    assert_eq!(status(&e).await["status"], "succeeded");
    assert_eq!(
        e.audit_events(Some("w"), 1).unwrap()[0]["action"],
        "grant.narrowed"
    );
    // Re-adding the removed node needs a new review: narrowing is not reversible.
    e.save(&two).unwrap();
    assert_eq!(e.grants(Some("w")).unwrap()[0]["state"], "invalid");
}

#[tokio::test]
async fn several_folder_grants_per_workflow_are_selected_by_alias() {
    let state = tempfile::tempdir().unwrap();
    let inbox = tempfile::tempdir().unwrap();
    let outbox = tempfile::tempdir().unwrap();
    std::fs::write(inbox.path().join("in.txt"), "incoming").unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&workflow(json!([
        {"id":"read","type":"file.read","parameters":{"folder":"inbox","path":"in.txt"}},
        {"id":"write","type":"file.create","parameters":{"folder":"outbox","path":"out.txt","text":"{{nodes.read.text}}"}}
    ])))
    .unwrap();
    // Only the inbox is granted: the outbox node is refused by alias.
    e.grant_folder("w", "inbox", inbox.path(), false).unwrap();
    let run = status(&e).await;
    assert_eq!(run["status"], "failed");
    assert!(run["error"].as_str().unwrap().contains("'outbox'"), "{run}");
    // A read-only grant never permits writes, even when the alias matches.
    e.grant_folder("w", "outbox", outbox.path(), false).unwrap();
    assert!(status(&e).await["error"]
        .as_str()
        .unwrap()
        .contains("read-only"));
    e.grant_folder("w", "outbox", outbox.path(), true).unwrap();
    assert_eq!(status(&e).await["status"], "succeeded");
    assert_eq!(
        std::fs::read_to_string(outbox.path().join("out.txt")).unwrap(),
        "incoming"
    );
    assert!(!inbox.path().join("out.txt").exists());
    assert_eq!(e.file_grants().unwrap().len(), 2);
    // Revoking one alias leaves the other.
    e.revoke_folder("w", Some("outbox")).unwrap();
    assert_eq!(e.file_grants().unwrap().len(), 1);
    assert!(e.grant_folder("w", "../bad", inbox.path(), false).is_err());
}

#[tokio::test]
async fn several_http_origins_and_computed_urls() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let w = workflow(json!([
        {"id":"a","type":"http.request","parameters":{"url":"http://127.0.0.1:1/a"}},
        {"id":"b","type":"http.request","parameters":{"url":"http://127.0.0.1:2/b","method":"POST"}}
    ]));
    e.save(&w).unwrap();
    e.grant_http("w", "http://127.0.0.1:1", &["GET".into()])
        .unwrap();
    e.grant_http("w", "http://127.0.0.1:2", &["POST".into()])
        .unwrap();
    let grants = e.http_grants().unwrap();
    assert_eq!(grants.len(), 2);
    // Each literal URL belongs only to its own origin's grant.
    assert!(e.grants(Some("w")).unwrap().iter().all(|g| g["uses"] == 1));
    // Editing the node of origin 2 leaves the origin-1 grant valid.
    let mut changed = w.clone();
    changed.nodes[1].parameters["url"] = json!("http://127.0.0.1:2/other");
    e.save(&changed).unwrap();
    let states: Vec<_> = e
        .http_grants()
        .unwrap()
        .iter()
        .map(|g| (g["origin"].clone(), g["state"].clone()))
        .collect();
    assert!(
        states.contains(&(json!("http://127.0.0.1:1"), json!("valid"))),
        "{states:?}"
    );
    assert!(
        states.contains(&(json!("http://127.0.0.1:2"), json!("invalid"))),
        "{states:?}"
    );
    // A computed URL can reach any granted origin, so it is a use of every HTTP grant.
    let mut computed = w.clone();
    computed.nodes.push(
        serde_json::from_value(
            json!({"id":"c","type":"http.request","parameters":{"url":"{{input.url}}"}}),
        )
        .unwrap(),
    );
    e.save(&computed).unwrap();
    assert!(e
        .http_grants()
        .unwrap()
        .iter()
        .all(|g| g["state"] == "invalid"));
    e.revoke_http_origin("w", Some("http://127.0.0.1:1"))
        .unwrap();
    assert_eq!(e.http_grants().unwrap().len(), 1);
}

#[tokio::test]
async fn audit_log_is_append_only() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path())
        .unwrap()
        .with_actor("test-client");
    e.save(&workflow(json!([reader("a.txt")]))).unwrap();
    let grant = e.grant_files("w", folder.path(), false).unwrap();
    e.revoke_grant(grant["id"].as_str().unwrap()).unwrap();
    let events = e.audit_events(None, 10).unwrap();
    assert_eq!(events[0]["action"], "grant.revoked");
    assert_eq!(events[1]["action"], "grant.created");
    assert_eq!(events[1]["actor"], "test-client");
    let conn = db(state.path());
    assert!(conn
        .execute("UPDATE audit_events SET action='forged'", [])
        .is_err());
    assert!(conn.execute("DELETE FROM audit_events", []).is_err());
    assert_eq!(e.audit_events(None, 10).unwrap().len(), 2);

    // Plugin installation and removal, and data deletion, are audited too.
    let plugin: nodin_core::Plugin = serde_json::from_value(json!({
        "schemaVersion":1,"id":"audited","name":"Audited","version":"1.0.0",
        "base":"data.set","parameters":{"value":1}
    }))
    .unwrap();
    e.install_unsigned_plugin(&plugin, false).unwrap();
    e.remove_plugin("audited").unwrap();
    e.delete_workflow("w").unwrap();
    let actions: Vec<_> = e
        .audit_events(None, 10)
        .unwrap()
        .iter()
        .map(|a| a["action"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        &actions[..3],
        ["workflow.deleted", "plugin.removed", "plugin.installed"]
    );
}

/// Build a schema-6 database exactly as the previous release created it.
fn legacy_v6(root: &Path, setup: &str) {
    let conn = db(root);
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
        CREATE TABLE migrations(version INTEGER PRIMARY KEY);
        INSERT INTO migrations VALUES(1),(2),(3),(4),(5),(6);
        CREATE TABLE workflows(id TEXT PRIMARY KEY,body TEXT NOT NULL,version INTEGER NOT NULL);
        CREATE TABLE versions(id TEXT,version INTEGER,body TEXT,PRIMARY KEY(id,version));
        CREATE TABLE runs(id TEXT PRIMARY KEY,workflow_id TEXT,status TEXT,body TEXT,created REAL);
        CREATE TABLE schedules(id TEXT PRIMARY KEY,interval REAL,next REAL);
        CREATE TABLE plugins(id TEXT PRIMARY KEY,body TEXT);
        CREATE TABLE service_control(id INTEGER PRIMARY KEY,stop INTEGER NOT NULL);
        CREATE TABLE cancellations(id TEXT PRIMARY KEY,requested REAL NOT NULL);
        CREATE TABLE file_grants(id TEXT PRIMARY KEY,workflow TEXT NOT NULL,root TEXT NOT NULL,writable INTEGER NOT NULL);
        CREATE TABLE http_grants(id TEXT PRIMARY KEY,workflow TEXT NOT NULL,origin TEXT NOT NULL,methods TEXT NOT NULL);
        CREATE TABLE local_settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
        CREATE TABLE credentials(id TEXT PRIMARY KEY,store_key TEXT NOT NULL UNIQUE);
        CREATE TABLE credential_grants(workflow TEXT NOT NULL,credential TEXT NOT NULL,definition TEXT NOT NULL,PRIMARY KEY(workflow,credential));
        INSERT INTO local_settings VALUES('credential_profile','legacy-profile');",
    )
    .unwrap();
    conn.execute_batch(setup).unwrap();
}
fn insert_workflow(root: &Path, w: &Workflow) -> String {
    let body = serde_json::to_string(w).unwrap();
    let conn = db(root);
    conn.execute(
        "INSERT INTO workflows VALUES(?,?,1)",
        rusqlite::params![w.id, body],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO versions VALUES(?,1,?)",
        rusqlite::params![w.id, body],
    )
    .unwrap();
    body
}

#[tokio::test]
async fn migration_keeps_valid_grants_marks_stale_ones_and_never_widens() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.txt"), "A").unwrap();
    let root = folder.path().canonicalize().unwrap();
    legacy_v6(state.path(), "");
    // `valid`: the stored definition equals the saved workflow.
    let valid = workflow(json!([reader("a.txt")]));
    let definition = insert_workflow(state.path(), &valid);
    // `stale`: the grant was given for an older definition.
    let mut stale: Workflow = serde_json::from_value(json!({"schemaVersion":1,"id":"stale","name":"S","nodes":[
        {"id":"h","type":"http.request","parameters":{"url":"https://example.invalid/x","credential":"api"}}]})).unwrap();
    let old_definition = serde_json::to_string(&stale).unwrap();
    stale.nodes[0].parameters["url"] = json!("https://example.invalid/changed");
    insert_workflow(state.path(), &stale);
    {
        let conn = db(state.path());
        conn.execute(
            "INSERT INTO file_grants VALUES('w',?,?,0)",
            rusqlite::params![definition, root.to_str().unwrap()],
        )
        .unwrap();
        conn.execute("INSERT INTO http_grants VALUES('stale',?,'https://example.invalid','[\"GET\",\"HEAD\"]')", [&old_definition]).unwrap();
        conn.execute("INSERT INTO credentials VALUES('api','store-key')", [])
            .unwrap();
        conn.execute(
            "INSERT INTO credential_grants VALUES('stale','api',?)",
            [&old_definition],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO runs VALUES('r1','w','succeeded','{\"id\":\"r1\"}',1.0)",
            [],
        )
        .unwrap();
    }

    let e = Engine::open(state.path()).unwrap();
    // Identical scopes, one grant per old row.
    let files = e.file_grants().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["root"], json!(root.to_str().unwrap()));
    assert_eq!(files[0]["writable"], false);
    assert_eq!(files[0]["alias"], "default");
    assert_eq!(files[0]["state"], "valid");
    let http = e.http_grants().unwrap();
    assert_eq!(http[0]["origin"], "https://example.invalid");
    assert_eq!(http[0]["methods"], json!(["GET", "HEAD"]));
    assert_eq!(http[0]["state"], "invalid");
    assert_eq!(e.credential_grants().unwrap()[0]["state"], "invalid");
    // The migrated grant works and history is intact.
    assert_eq!(status(&e).await["status"], "succeeded");
    assert!(e.run_record("r1").is_ok());
    // A stale grant stays unusable until it is reviewed again.
    let denied = e.run("stale", Value::Null).await.unwrap();
    assert!(
        denied["error"].as_str().unwrap().contains("stale"),
        "{denied}"
    );
    // Each migrated grant is audited; old rows are kept read-only for rollback analysis.
    let migrated = e
        .audit_events(None, 100)
        .unwrap()
        .into_iter()
        .filter(|a| a["action"] == "grant.migrated")
        .count();
    assert_eq!(migrated, 3);
    let conn = db(state.path());
    let legacy: i64 = conn
        .query_row("SELECT COUNT(*) FROM legacy_file_grants", [], |r| r.get(0))
        .unwrap();
    assert_eq!(legacy, 1);
    let version: i64 = conn
        .query_row("SELECT MAX(version) FROM migrations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    // A full pre-migration backup holds the schema-6 data unchanged.
    let backups: Vec<_> = std::fs::read_dir(state.path().join("backups"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    let backup = Connection::open(&backups[0]).unwrap();
    let old: i64 = backup
        .query_row("SELECT COUNT(*) FROM file_grants", [], |r| r.get(0))
        .unwrap();
    assert_eq!(old, 1);
    // Reopening does not migrate or back up again.
    drop(e);
    Engine::open(state.path()).unwrap();
    assert_eq!(
        std::fs::read_dir(state.path().join("backups"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn older_binary_sees_no_grants_after_migration() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    legacy_v6(state.path(), "");
    let w = workflow(json!([reader("a.txt")]));
    let definition = insert_workflow(state.path(), &w);
    db(state.path())
        .execute(
            "INSERT INTO file_grants VALUES('w',?,?,1)",
            rusqlite::params![definition, folder.path().to_str().unwrap()],
        )
        .unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.revoke_files("w").unwrap();
    drop(e);
    // What a schema-6 binary runs on open: it recreates its grant tables empty,
    // so it fails closed instead of honouring grants revoked in the new release.
    let conn = db(state.path());
    conn.execute_batch("CREATE TABLE IF NOT EXISTS file_grants(id TEXT PRIMARY KEY,workflow TEXT NOT NULL,root TEXT NOT NULL,writable INTEGER NOT NULL);").unwrap();
    let visible: i64 = conn
        .query_row("SELECT COUNT(*) FROM file_grants", [], |r| r.get(0))
        .unwrap();
    assert_eq!(visible, 0);
}

#[test]
fn newer_schema_is_refused_without_changes() {
    let state = tempfile::tempdir().unwrap();
    drop(Engine::open(state.path()).unwrap());
    db(state.path())
        .execute("INSERT INTO migrations VALUES(?)", [SCHEMA_VERSION + 1])
        .unwrap();
    let before = std::fs::read(state.path().join("nodin-rust.sqlite")).unwrap();
    let error = Engine::open(state.path())
        .err()
        .expect("newer schema must be refused")
        .to_string();
    assert!(error.contains("newer than this binary supports"), "{error}");
    assert_eq!(
        std::fs::read(state.path().join("nodin-rust.sqlite")).unwrap(),
        before
    );
    assert!(!state.path().join("backups").exists());
}

#[test]
fn migration_failure_rolls_back_and_keeps_old_grants() {
    let state = tempfile::tempdir().unwrap();
    legacy_v6(
        state.path(),
        // A pre-existing object named like a v7 table makes migration 7 fail midway.
        "CREATE TABLE audit_events(x INTEGER);
         INSERT INTO file_grants VALUES('w','{}','/tmp',0);",
    );
    assert!(Engine::open(state.path()).is_err());
    let conn = db(state.path());
    let version: i64 = conn
        .query_row("SELECT MAX(version) FROM migrations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 6);
    let kept: i64 = conn
        .query_row("SELECT COUNT(*) FROM file_grants", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, 1);
    let grants: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name='grants'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(grants, 0);
}

/// Never wider: for many generated scopes, migration preserves each scope exactly.
#[test]
fn migration_never_widens_scope_property() {
    let mut seed: u64 = 0x5eed_2026_1219;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let all = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];
    for case in 0..40 {
        let state = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        legacy_v6(state.path(), "");
        let writable = next() % 2 == 0;
        let methods: Vec<&str> = all.iter().copied().filter(|_| next() % 2 == 0).collect();
        let methods = if methods.is_empty() {
            vec!["GET"]
        } else {
            methods
        };
        let port = 1 + next() % 60000;
        let origin = format!("http://127.0.0.1:{port}");
        let w = workflow(
            json!([reader("x"), {"id":"h","type":"http.request","parameters":{"url":format!("{origin}/p")}}]),
        );
        let definition = insert_workflow(state.path(), &w);
        let root = folder.path().to_str().unwrap().to_owned();
        let conn = db(state.path());
        conn.execute(
            "INSERT INTO file_grants VALUES('w',?,?,?)",
            rusqlite::params![definition, root, writable],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO http_grants VALUES('w',?,?,?)",
            rusqlite::params![definition, origin, serde_json::to_string(&methods).unwrap()],
        )
        .unwrap();
        drop(conn);
        let e = Engine::open(state.path()).unwrap();
        let f = &e.file_grants().unwrap()[0];
        assert_eq!(f["root"], json!(root), "case {case}");
        assert_eq!(f["writable"], json!(writable), "case {case}");
        let h = &e.http_grants().unwrap()[0];
        assert_eq!(h["origin"], json!(origin), "case {case}");
        assert_eq!(h["methods"], json!(methods), "case {case}");
        assert_eq!(e.grants(Some("w")).unwrap().len(), 2, "case {case}");
    }
}

/// LF-12: label and description edits keep an HTTP grant; changing the
/// method, the credential a request sends or the URL origin invalidates it.
#[tokio::test]
async fn http_grant_tracks_method_credential_and_origin_but_not_labels() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let w = workflow(json!([
        {"id":"a","type":"http.request","parameters":{"url":"https://api.example.com/v1","method":"GET"}}
    ]));
    e.save(&w).unwrap();
    e.grant_http(
        "w",
        "https://api.example.com",
        &["GET".into(), "POST".into()],
    )
    .unwrap();
    let state_of = |e: &Engine| e.http_grants().unwrap()[0]["state"].clone();

    let mut labelled = w.clone();
    labelled.name = "Renamed workflow".into();
    labelled.nodes[0]
        .extra
        .insert("label".into(), json!("Fetch"));
    labelled.nodes[0]
        .extra
        .insert("description".into(), json!("Reads the API"));
    labelled.nodes[0].position = json!({"x": 10, "y": 20});
    e.save(&labelled).unwrap();
    assert_eq!(state_of(&e), "valid");

    for (field, value) in [
        ("method", json!("POST")),
        ("credential", json!("api-token")),
    ] {
        let mut changed = labelled.clone();
        changed.nodes[0].parameters[field] = value;
        e.save(&changed).unwrap();
        assert_eq!(state_of(&e), "invalid", "{field} change must invalidate");
        e.save(&labelled).unwrap();
        assert_eq!(state_of(&e), "valid", "restoring {field} revalidates");
    }

    // Moving the request to another origin leaves the old origin's grant with
    // no uses (narrowed, never widened) and the new origin ungranted.
    let mut moved = labelled.clone();
    moved.nodes[0].parameters["url"] = json!("https://other.example.com/v1");
    e.save(&moved).unwrap();
    assert_eq!(e.grants(Some("w")).unwrap()[0]["uses"], 0);
    let run = e.run("w", Value::Null).await.unwrap();
    assert_eq!(run["status"], "failed");
    assert!(
        run["error"].as_str().unwrap().contains("outside the grant"),
        "{run}"
    );
    // Narrowing is not reversible: moving back needs a new review.
    e.save(&labelled).unwrap();
    assert_eq!(state_of(&e), "invalid");
}
