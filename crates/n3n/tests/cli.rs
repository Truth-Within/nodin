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
