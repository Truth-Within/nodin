//! Signed plugin packages, trust store and revocation (ADR-015), and
//! migration 8.
use nodin_core::{trust, Engine, Plugin, Workflow};
use serde_json::{json, Value};

fn manifest(schema: u32) -> Plugin {
    serde_json::from_value(json!({
        "schemaVersion": schema, "id": "greet", "name": "Greeting", "version": "1.0.0",
        "base": "data.set", "parameters": {"value": "hello"}, "publisher": "Example Publisher"
    }))
    .unwrap()
}
fn uses_plugin(e: &Engine) {
    let w: Workflow =
        serde_json::from_value(json!({"schemaVersion":1,"id":"w","name":"W","nodes":[
            {"id":"g","type":"plugin.greet"}
        ]}))
        .unwrap();
    e.save(&w).unwrap();
}
fn signed() -> (Value, Value) {
    let key = trust::generate_key();
    let package = trust::sign(&manifest(2), &key).unwrap();
    (key, package)
}

#[tokio::test]
async fn trusted_signed_package_installs_and_runs() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let (key, package) = signed();
    let refused = e.install_package(&package, false).unwrap_err().to_string();
    assert!(refused.contains("not in the trust store"), "{refused}");
    e.trust_key("Example Publisher", key["publicKey"].as_str().unwrap())
        .unwrap();
    let installed = e.install_package(&package, false).unwrap();
    assert_eq!(installed["trust"], "signed");
    assert_eq!(e.plugins().unwrap()[0]["signer"], key["keyId"]);
    uses_plugin(&e);
    let run = e.run("w", Value::Null).await.unwrap();
    assert_eq!(run["nodes"]["g"]["output"], "hello");
    // The secret key never reaches the engine's storage.
    let db = std::fs::read(state.path().join("nodin-rust.sqlite")).unwrap();
    let secret = key["secretKey"].as_str().unwrap().as_bytes();
    assert!(!db.windows(secret.len()).any(|w| w == secret));
}

#[test]
fn tampered_or_mismatched_packages_are_refused() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let (key, package) = signed();
    e.trust_key("Example", key["publicKey"].as_str().unwrap())
        .unwrap();

    let mut changed = package.clone();
    changed["manifest"]["parameters"]["value"] = json!("goodbye");
    assert!(e
        .install_package(&changed, false)
        .unwrap_err()
        .to_string()
        .contains("content hash"));

    let mut rehashed = changed.clone();
    rehashed["signature"]["contentHash"] = json!(trust::content_hash(&rehashed["manifest"]));
    assert!(e
        .install_package(&rehashed, false)
        .unwrap_err()
        .to_string()
        .contains("signature is invalid"));

    let other = trust::generate_key();
    let mut swapped = package.clone();
    swapped["signature"]["publicKey"] = other["publicKey"].clone();
    assert!(e.install_package(&swapped, false).is_err());

    let mut v1 = package.clone();
    v1["manifest"]["schemaVersion"] = json!(1);
    assert!(e.install_package(&v1, false).is_err());
    assert!(e.plugins().unwrap().is_empty());
}

#[test]
fn unsigned_manifests_are_local_and_schema_two_needs_a_signature() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    assert!(e
        .install_unsigned_plugin(&manifest(2), false)
        .unwrap_err()
        .to_string()
        .contains("signed package"));
    let installed = e.install_unsigned_plugin(&manifest(1), false).unwrap();
    assert_eq!(installed["trust"], "local-unsigned");
    assert_eq!(
        e.node_type("plugin.greet").unwrap()["plugin"]["trust"],
        Value::Null
    );
    let catalog = e.node_catalog().unwrap();
    assert_eq!(catalog.last().unwrap()["plugin"]["trust"], "local-unsigned");
    assert!(trust::sign(&manifest(1), &trust::generate_key()).is_err());
}

#[tokio::test]
async fn revoking_a_plugin_blocks_runs_resume_and_reinstall() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.install_unsigned_plugin(&manifest(1), false).unwrap();
    let w: Workflow = serde_json::from_value(json!({"schemaVersion":1,"id":"w","name":"W",
        "nodes":[{"id":"gate","type":"flow.approval"},{"id":"g","type":"plugin.greet"}],
        "connections":[{"from":"gate","to":"g"}]}))
    .unwrap();
    e.save(&w).unwrap();
    let waiting = e.run("w", Value::Null).await.unwrap();
    assert_eq!(waiting["status"], "waiting_approval");

    e.revoke("plugin", "greet", "compromised").unwrap();
    assert!(e
        .run("w", Value::Null)
        .await
        .unwrap_err()
        .to_string()
        .contains("revoked"));
    // Approving refuses; the run stays waiting (it can still be cancelled)
    // and its history stays inspectable.
    let refused = e
        .approve(waiting["id"].as_str().unwrap())
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("revoked"), "{refused}");
    let record = e.run_record(waiting["id"].as_str().unwrap()).unwrap();
    assert_eq!(record["status"], "waiting_approval");
    assert!(!e
        .integrations()
        .unwrap()
        .contains(&"plugin.greet".to_string()));
    assert_eq!(e.plugins().unwrap()[0]["trust"], "revoked");
    e.remove_plugin("greet").unwrap();
    assert!(e
        .install_unsigned_plugin(&manifest(1), false)
        .unwrap_err()
        .to_string()
        .contains("revoked"));

    e.unrevoke("plugin", "greet").unwrap();
    e.install_unsigned_plugin(&manifest(1), false).unwrap();
    assert_eq!(
        e.run("w", Value::Null).await.unwrap()["status"],
        "waiting_approval"
    );
    let actions: Vec<_> = e
        .audit_events(None, 50)
        .unwrap()
        .iter()
        .map(|a| a["action"].as_str().unwrap().to_owned())
        .collect();
    assert!(actions.contains(&"plugin.revoked".into()));
    assert!(actions.contains(&"plugin.unrevoked".into()));
}

#[tokio::test]
async fn revoked_or_untrusted_keys_block_their_plugins() {
    let state = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    let (key, package) = signed();
    let key_id = key["keyId"].as_str().unwrap();
    e.trust_key("Example", key["publicKey"].as_str().unwrap())
        .unwrap();
    e.install_package(&package, false).unwrap();
    uses_plugin(&e);

    e.untrust_key(key_id).unwrap();
    assert_eq!(e.plugins().unwrap()[0]["trust"], "untrusted");
    assert!(e
        .run("w", Value::Null)
        .await
        .unwrap_err()
        .to_string()
        .contains("no longer trusted"));

    e.trust_key("Example", key["publicKey"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        e.run("w", Value::Null).await.unwrap()["status"],
        "succeeded"
    );

    e.revoke("key", key_id, "key leaked").unwrap();
    assert_eq!(e.plugins().unwrap()[0]["trust"], "revoked");
    assert!(e.run("w", Value::Null).await.is_err());
    assert!(e
        .install_package(&package, true)
        .unwrap_err()
        .to_string()
        .contains("revoked"));
    assert!(e
        .trust_key("Again", key["publicKey"].as_str().unwrap())
        .unwrap_err()
        .to_string()
        .contains("revoked"));
    assert_eq!(e.revocations().unwrap().len(), 1);
}

#[test]
fn migration_8_keeps_plugins_as_local_unsigned_with_a_backup() {
    let state = tempfile::tempdir().unwrap();
    {
        let e = Engine::open(state.path()).unwrap();
        e.install_unsigned_plugin(&manifest(1), false).unwrap();
    }
    // Turn the database back into schema 7, as the previous release left it.
    let db = rusqlite::Connection::open(state.path().join("nodin-rust.sqlite")).unwrap();
    db.execute_batch(
        "DELETE FROM migrations WHERE version>=8;
         DROP TABLE run_snapshots; DROP TABLE node_runs; DROP TABLE blobs; DROP TABLE run_events;
         DROP TABLE jobs; DROP TABLE wakeups;
         DROP INDEX runs_by_created; DROP INDEX runs_by_status; DROP INDEX runs_by_workflow;
         ALTER TABLE runs DROP COLUMN format; ALTER TABLE runs DROP COLUMN finished;
         ALTER TABLE runs DROP COLUMN trace_id; ALTER TABLE runs DROP COLUMN pinned;
         CREATE TABLE schedules(id TEXT PRIMARY KEY,interval REAL,next REAL);
         ALTER TABLE plugins DROP COLUMN signer;
         ALTER TABLE plugins DROP COLUMN signature;
         DROP TABLE plugin_trust; DROP TABLE plugin_revocations;",
    )
    .unwrap();
    drop(db);
    let e = Engine::open(state.path()).unwrap();
    assert_eq!(e.plugins().unwrap()[0]["trust"], "local-unsigned");
    let backups: Vec<_> = std::fs::read_dir(state.path().join("backups"))
        .unwrap()
        .map(|d| d.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        backups.iter().any(|b| b.starts_with("nodin-rust-schema7-")),
        "{backups:?}"
    );
}
