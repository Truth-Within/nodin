use nodin_core::{Engine, Workflow};
use serde_json::{json, Value};
fn workflow(kind: &str, path: &str) -> Workflow {
    serde_json::from_value(json!({"schemaVersion":1,"id":"files","name":"Files","nodes":[{"id":"f","type":kind,"parameters":{"path":path,"text":"hello"}}]})).unwrap()
}
#[tokio::test]
async fn file_grants_are_explicit_bound_and_revocable() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&workflow("file.create", "new.txt")).unwrap();
    assert_eq!(
        e.run("files", Value::Null).await.unwrap()["status"],
        "failed"
    );
    e.grant_files("files", folder.path(), false).unwrap();
    assert_eq!(
        e.run("files", Value::Null).await.unwrap()["status"],
        "failed"
    );
    e.grant_files("files", folder.path(), true).unwrap();
    assert_eq!(
        e.run("files", Value::Null).await.unwrap()["status"],
        "succeeded"
    );
    assert_eq!(
        std::fs::read_to_string(folder.path().join("new.txt")).unwrap(),
        "hello"
    );
    assert_eq!(
        e.run("files", Value::Null).await.unwrap()["status"],
        "failed"
    );
    e.save(&workflow("file.read", "new.txt")).unwrap();
    assert!(e.run("files", Value::Null).await.unwrap()["error"]
        .as_str()
        .unwrap()
        .contains("stale"));
    e.grant_files("files", folder.path(), false).unwrap();
    assert_eq!(
        e.run("files", Value::Null).await.unwrap()["nodes"]["f"]["output"]["text"],
        "hello"
    );
    e.revoke_files("files").unwrap();
    assert_eq!(
        e.run("files", Value::Null).await.unwrap()["status"],
        "failed"
    );
}
#[tokio::test]
async fn traversal_and_oversized_reads_fail() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&workflow("file.read", "../escape")).unwrap();
    e.grant_files("files", folder.path(), false).unwrap();
    assert_eq!(
        e.run("files", Value::Null).await.unwrap()["status"],
        "failed"
    );
    std::fs::write(folder.path().join("large"), vec![b'a'; 1024 * 1024 + 1]).unwrap();
    e.save(&workflow("file.read", "large")).unwrap();
    e.grant_files("files", folder.path(), false).unwrap();
    assert!(e.run("files", Value::Null).await.unwrap()["error"]
        .as_str()
        .unwrap()
        .contains("1 MiB"));
}
#[cfg(unix)]
#[tokio::test]
async fn symlink_escape_is_denied_by_directory_capability() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret"), "outside").unwrap();
    std::os::unix::fs::symlink(outside.path(), folder.path().join("escape")).unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&workflow("file.read", "escape/secret")).unwrap();
    e.grant_files("files", folder.path(), false).unwrap();
    assert_eq!(
        e.run("files", Value::Null).await.unwrap()["status"],
        "failed"
    );
    e.save(&workflow("file.create", "escape/new")).unwrap();
    e.grant_files("files", folder.path(), true).unwrap();
    assert_eq!(
        e.run("files", Value::Null).await.unwrap()["status"],
        "failed"
    );
    assert!(!outside.path().join("new").exists());
}

#[tokio::test]
async fn creates_directory_and_lists_entries() {
    let state = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let e = Engine::open(state.path()).unwrap();
    e.save(&workflow("file.mkdir", "nested/reports")).unwrap();
    e.grant_files("files", folder.path(), true).unwrap();
    assert_eq!(
        e.run("files", Value::Null).await.unwrap()["status"],
        "succeeded"
    );
    assert!(folder.path().join("nested/reports").is_dir());
    e.save(&workflow("file.list", "nested")).unwrap();
    e.grant_files("files", folder.path(), false).unwrap();
    assert_eq!(
        e.run("files", Value::Null).await.unwrap()["nodes"]["f"]["output"]["entries"],
        json!(["reports"])
    );
}
