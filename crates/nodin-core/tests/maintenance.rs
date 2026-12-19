//! Database reliability (H1, ADR-013, LF-15): backup and restore verified by
//! content digest, restore refusals, retention with pinning and blob garbage
//! collection, paged history without a cap, an interrupted migration that
//! leaves the database untouched, and network-filesystem detection.
use nodin_core::{maintenance, Engine, Workflow};
use serde_json::{json, Value};

fn wf(id: &str, value: Value, settings: Value) -> Workflow {
    serde_json::from_value(json!({
        "schemaVersion":1,"id":id,"name":id,"settings":settings,
        "nodes":[{"id":"a","type":"data.set","parameters":{"value":value}}]
    }))
    .unwrap()
}

fn db(root: &std::path::Path) -> rusqlite::Connection {
    rusqlite::Connection::open(root.join("nodin-rust.sqlite")).unwrap()
}

#[tokio::test]
async fn backup_and_restore_round_trip_by_content_digest() {
    let home = tempfile::tempdir().unwrap();
    let e = Engine::open(home.path()).unwrap();
    e.save(&wf("small", json!(1), json!({}))).unwrap();
    e.save(&wf("large", json!("b".repeat(100_000)), json!({})))
        .unwrap();
    e.run("small", Value::Null).await.unwrap();
    e.run("large", Value::Null).await.unwrap();
    e.schedule("small", 600.0).unwrap();
    // A credential row with a grant: its secret is never part of a backup.
    db(home.path())
        .execute_batch(
            "INSERT INTO credentials VALUES('api','store-key-1');
             INSERT INTO grants VALUES('g1','small','credential','credential.use','api','{\"credential\":\"api\"}','[]','x','valid',0,'test');",
        )
        .unwrap();
    let digest = e.content_digest().unwrap();

    let out = tempfile::tempdir().unwrap();
    let target = out.path().join("backup");
    let report = e.backup(&target).unwrap();
    let manifest = &report["manifest"];
    assert_eq!(manifest["counts"]["runs"], 2);
    assert_eq!(manifest["blobs"].as_array().unwrap().len(), 1);
    assert_eq!(manifest["credentialsNeedingReentry"], json!(["api"]));
    // A second backup into the same place is refused.
    assert!(e.backup(&target).is_err());

    let restored = out.path().join("home");
    let result = nodin_core::restore(&target, &restored).unwrap();
    assert_eq!(result["digest"], json!(digest), "{result}");
    let r = Engine::open(&restored).unwrap();
    assert_eq!(r.content_digest().unwrap(), digest);
    assert_eq!(r.runs().unwrap(), e.runs().unwrap());
    assert_eq!(r.doctor().unwrap()["ok"], true);
    // Credentials are reported, never restored as values.
    let creds = &result["credentials"];
    assert!(
        creds["needReentry"] == json!(["api"]) || creds["unverified"] == json!(["api"]),
        "{creds}"
    );

    // Refusals: a non-empty target, a damaged database, a newer schema.
    assert!(nodin_core::restore(&target, &restored)
        .unwrap_err()
        .to_string()
        .contains("not empty"));
    let damaged = out.path().join("damaged");
    copy_dir(&target, &damaged);
    let mut bytes = std::fs::read(damaged.join("nodin-rust.sqlite")).unwrap();
    let n = bytes.len() - 100;
    bytes[n] ^= 0xFF;
    std::fs::write(damaged.join("nodin-rust.sqlite"), bytes).unwrap();
    assert!(nodin_core::restore(&damaged, &out.path().join("h2"))
        .unwrap_err()
        .to_string()
        .contains("hash"));
    let newer = out.path().join("newer");
    copy_dir(&target, &newer);
    rusqlite::Connection::open(newer.join("nodin-rust.sqlite"))
        .unwrap()
        .execute("INSERT INTO migrations VALUES(999)", [])
        .unwrap();
    let mut m: Value =
        serde_json::from_slice(&std::fs::read(newer.join("manifest.json")).unwrap()).unwrap();
    use sha2::Digest;
    m["database"]["sha256"] = json!(hex::encode(sha2::Sha256::digest(
        std::fs::read(newer.join("nodin-rust.sqlite")).unwrap()
    )));
    std::fs::write(newer.join("manifest.json"), m.to_string()).unwrap();
    let err = nodin_core::restore(&newer, &out.path().join("h3"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("newer"), "{err}");
    assert!(!out.path().join("h3").join("nodin-rust.sqlite").exists());
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[tokio::test]
async fn retention_keeps_pinned_and_unfinished_runs_and_collects_blobs() {
    let home = tempfile::tempdir().unwrap();
    let e = Engine::open(home.path()).unwrap();
    e.save(&wf("big", json!("p".repeat(80_000)), json!({})))
        .unwrap();
    let mut ids = vec![];
    for _ in 0..5 {
        ids.push(
            e.run("big", Value::Null).await.unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    // Same content: one blob shared by five runs.
    let refs: i64 = db(home.path())
        .query_row("SELECT SUM(refs) FROM blobs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(refs, 5);
    e.pin_run(&ids[0], true).unwrap();
    let waiting: Workflow = serde_json::from_value(json!({
        "schemaVersion":1,"id":"big","name":"big",
        "nodes":[{"id":"w","type":"flow.wait","parameters":{"mode":"event","event":"go"}}]
    }))
    .unwrap();
    e.save(&waiting).unwrap();
    let paused = e.run("big", Value::Null).await.unwrap();

    let dry = e.prune_runs(Some(0.0), None, None, true).unwrap();
    assert_eq!(dry["runs"], 4, "{dry}");
    let result = e.prune_runs(None, Some(1), Some("big"), false).unwrap();
    // keep 1 newest (the paused run, never pruned anyway); the pinned one stays.
    assert_eq!(result["deleted"], 4, "{result}");
    let left: Vec<String> = e
        .runs()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(left.len(), 2);
    assert!(left.contains(&ids[0]));
    assert!(left.contains(&paused["id"].as_str().unwrap().to_owned()));
    // The blob is still referenced by the pinned run.
    assert_eq!(e.doctor().unwrap()["ok"], true);
    e.pin_run(&ids[0], false).unwrap();
    e.prune_runs(Some(0.0), None, None, false).unwrap();
    let blobs: i64 = db(home.path())
        .query_row("SELECT COUNT(*) FROM blobs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(blobs, 0);
    assert_eq!(
        std::fs::read_dir(home.path().join("blobs/sha256"))
            .unwrap()
            .flat_map(|d| std::fs::read_dir(d.unwrap().path()).unwrap())
            .count(),
        0
    );
    // Per-workflow policy through the sweep; invalid policies are refused.
    e.save(&wf("kept", json!(1), json!({"retention": {"maxRuns": 2}})))
        .unwrap();
    for _ in 0..4 {
        e.run("kept", Value::Null).await.unwrap();
    }
    e.retention_sweep().unwrap();
    assert_eq!(e.runs_page(None, 100, Some("kept")).unwrap().len(), 2);
    assert!(e
        .save(&wf("bad", json!(1), json!({"retention": {"maxRuns": 0}})))
        .is_err());
    assert!(e
        .save(&wf(
            "bad",
            json!(1),
            json!({"retention": {"forever": true}})
        ))
        .is_err());
    // Pruning is audited.
    let audit = e.audit_events(None, 100).unwrap();
    assert!(audit.iter().any(|a| a["action"] == "runs.pruned"));
}

#[tokio::test]
async fn history_pages_without_a_cap() {
    let home = tempfile::tempdir().unwrap();
    let e = Engine::open(home.path()).unwrap();
    e.save(&wf("many", json!(1), json!({}))).unwrap();
    for _ in 0..250 {
        e.run("many", Value::Null).await.unwrap();
    }
    assert_eq!(e.runs().unwrap().len(), 100);
    let mut seen = vec![];
    let mut before = None;
    loop {
        let page = e.runs_page(before.clone(), 100, None).unwrap();
        if page.is_empty() {
            break;
        }
        let last = page.last().unwrap();
        before = Some((
            last["created"].as_f64().unwrap(),
            last["id"].as_str().unwrap().to_owned(),
        ));
        seen.extend(
            page.into_iter()
                .map(|r| (r["created"].as_f64().unwrap(), r["id"].clone())),
        );
    }
    assert_eq!(seen.len(), 250);
    assert!(seen.windows(2).all(|w| w[0].0 >= w[1].0));
    let unique: std::collections::BTreeSet<String> =
        seen.iter().map(|(_, id)| id.to_string()).collect();
    assert_eq!(unique.len(), 250);
}

#[tokio::test]
async fn an_interrupted_migration_leaves_the_database_as_it_was() {
    let home = tempfile::tempdir().unwrap();
    let record = {
        let e = Engine::open(home.path()).unwrap();
        e.save(&wf("w", json!(1), json!({}))).unwrap();
        e.run("w", Value::Null).await.unwrap()
    };
    // Back to schema 8, with an obstacle that makes migration 9 fail midway.
    db(home.path())
        .execute_batch(
            "DELETE FROM migrations WHERE version>=9;
             DROP TABLE run_snapshots; DROP TABLE node_runs; DROP TABLE blobs; DROP TABLE run_events;
             DROP TABLE wakeups;
             DROP TABLE runs;
             CREATE TABLE runs(id TEXT PRIMARY KEY,workflow_id TEXT,status TEXT,body TEXT,created REAL);
             CREATE TABLE schedules(id TEXT PRIMARY KEY,interval REAL,next REAL);",
        )
        .unwrap();
    db(home.path())
        .execute(
            "INSERT INTO runs VALUES(?,?,?,?,?)",
            rusqlite::params![
                record["id"].as_str(),
                "w",
                "succeeded",
                record.to_string(),
                record["created"].as_f64()
            ],
        )
        .unwrap();
    // `jobs` still exists, so migration 9's CREATE TABLE jobs fails.
    let err = Engine::open(home.path())
        .err()
        .expect("migration must fail")
        .to_string();
    assert!(err.contains("jobs"), "{err}");
    let conn = db(home.path());
    let version: i64 = conn
        .query_row("SELECT MAX(version) FROM migrations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 8, "the failed step rolled back");
    let columns: i64 = conn
        .query_row("SELECT COUNT(*) FROM pragma_table_info('runs')", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(columns, 5, "no half-applied ALTER TABLE");
    let body: String = conn
        .query_row("SELECT body FROM runs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap(), record);
    // And the pre-migration backup is there to restore from.
    let backups: Vec<_> = std::fs::read_dir(home.path().join("backups"))
        .unwrap()
        .map(|d| d.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(backups.iter().any(|b| b.starts_with("nodin-rust-schema8-")));
    // Once the obstacle is gone the migration completes.
    conn.execute_batch("DROP TABLE jobs").unwrap();
    drop(conn);
    let e = Engine::open(home.path()).unwrap();
    assert_eq!(
        e.run_record(record["id"].as_str().unwrap()).unwrap(),
        record
    );
}

#[test]
fn network_filesystems_are_recognised() {
    use maintenance::{linux_fs_kind, mac_fs_kind, FsKind};
    assert_eq!(linux_fs_kind(0x6969), FsKind::Network("NFS".into()));
    assert_eq!(
        linux_fs_kind(0xFF53_4D42u32 as i64),
        FsKind::Network("CIFS".into())
    );
    assert_eq!(linux_fs_kind(0xEF53), FsKind::Local); // ext4
    assert_eq!(linux_fs_kind(0x0102_1994), FsKind::Local); // tmpfs
    assert_eq!(mac_fs_kind("smbfs"), FsKind::Network("smbfs".into()));
    assert_eq!(mac_fs_kind("apfs"), FsKind::Local);
    let here = tempfile::tempdir().unwrap();
    assert_eq!(maintenance::fs_kind(here.path()), FsKind::Local);
}
