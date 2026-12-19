use nodin_core::{Engine, SecretString, Workflow};
use serde_json::json;

#[tokio::test]
async fn invalid_secrets_and_missing_grants_fail_without_touching_store() {
    let root = tempfile::tempdir().unwrap();
    let engine = Engine::open(root.path()).unwrap();
    for (id, secret) in [
        ("../bad", "token"),
        ("valid", ""),
        ("valid", "header\r\ninjection"),
    ] {
        assert!(engine
            .set_credential(id, SecretString::new(secret.into()), false)
            .await
            .is_err());
    }
    assert!(engine.credentials().unwrap().is_empty());
    let w: Workflow = serde_json::from_value(json!({"schemaVersion":1,"id":"auth","name":"Auth","nodes":[{"id":"http","type":"http.request","parameters":{"url":"http://127.0.0.1:1/","credential":"absent"}}]})).unwrap();
    engine.save(&w).unwrap();
    engine
        .grant_http("auth", "http://127.0.0.1:1", &["GET".into()])
        .unwrap();
    assert!(engine.grant_credential("auth", "absent").is_err());
    let result = engine.run("auth", json!(null)).await.unwrap();
    assert_eq!(result["status"], "failed");
    assert!(result.to_string().contains("Credential access denied"));
    assert!(engine.credential_grants().unwrap().is_empty());
}

#[tokio::test]
#[ignore = "Requires an available unlocked native OS credential store; run explicitly"]
async fn native_store_authenticated_http_and_redaction() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let root = tempfile::tempdir().unwrap();
    let engine = Engine::open(root.path()).unwrap();
    std::env::set_var("NODIN_LOG", "debug");
    nodin_core::logging::init(root.path(), "cli").unwrap();
    let secret = SecretString::new(format!("nodin-test-{}", uuid::Uuid::new_v4()));
    engine
        .set_credential("disposable", secret.clone(), false)
        .await
        .unwrap();
    // Always attempt removal even if the body fails.
    let result: anyhow::Result<()> = async {
        let other = Engine::open(root.path())?;
        assert_eq!(other.credentials()?[0]["id"], "disposable");
        assert!(other.set_credential("disposable", SecretString::new("replacement".into()), false).await.is_err());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let origin = format!("http://{}", listener.local_addr()?);
        let w: Workflow = serde_json::from_value(json!({"schemaVersion":1,"id":"auth","name":"Auth","nodes":[{"id":"http","type":"http.request","parameters":{"url":format!("{origin}/"),"credential":"disposable"}}]}))?;
        other.save(&w)?;
        other.grant_http("auth", &origin, &["GET".into()])?;
        assert_eq!(other.run("auth", json!(null)).await?["status"], "failed");
        other.grant_credential("auth", "disposable")?;
        // A database failure during replacement must preserve the old secret and grant.
        let db = rusqlite::Connection::open(root.path().join("nodin-rust.sqlite"))?;
        db.execute_batch("CREATE TRIGGER reject_replacement BEFORE INSERT ON credentials BEGIN SELECT RAISE(ABORT,'test failure'); END;")?;
        assert!(other.set_credential("disposable", SecretString::new("must-not-become-active".into()), true).await.is_err());
        db.execute_batch("DROP TRIGGER reject_replacement;")?;
        assert_eq!(other.credential_grants()?.len(),1);
        let expected = secret.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut bytes = vec![0; 8192];
            let mut used = 0;
            loop {
                let n = stream.read(&mut bytes[used..]).await.unwrap();
                assert!(n > 0);
                used += n;
                if bytes[..used].windows(4).any(|w| w == b"\r\n\r\n") {break;}
            }
            let request = String::from_utf8_lossy(&bytes[..used]);
            assert!(request.contains(&format!("Bearer {}", expected.as_str())), "Missing bearer header");
            let body = json!({"echo":expected.as_str(),"ok":true}).to_string();
            let response = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body);
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        let run = other.run("auth", json!(null)).await?;
        tokio::time::timeout(std::time::Duration::from_secs(10),server).await??;
        assert_eq!(run["status"], "succeeded");
        assert_eq!(run["nodes"]["http"]["output"]["json"]["echo"], "[REDACTED]");
        assert!(!run.to_string().contains(secret.as_str()));
        assert!(!serde_json::to_string(&other.runs()?)?.contains(secret.as_str()));
        assert!(!serde_json::to_string(&other.workflow("auth")?)?.contains(secret.as_str()));
        other.revoke_credential("auth", "disposable")?;
        assert_eq!(other.run("auth", json!(null)).await?["status"], "failed");
        other.grant_credential("auth", "disposable")?;
        // Presentation edits (name, position) keep the credential grant usable (ADR-005)...
        let mut renamed = w.clone(); renamed.name = "Changed".into(); renamed.nodes[0].position = json!({"x": 40, "y": 80}); other.save(&renamed)?;
        assert_eq!(other.credential_grants()?[0]["state"], "valid");
        // ...but changing where the credential is sent invalidates it.
        let mut moved = w.clone(); moved.nodes[0].parameters["url"] = json!(format!("{origin}/elsewhere")); other.save(&moved)?;
        other.grant_http("auth", &origin, &["GET".into()])?;
        let denied = other.run("auth", json!(null)).await?;
        assert!(denied.to_string().contains("Credential grant is stale"));
        other.set_credential("disposable", SecretString::new("replacement".into()), true).await?;
        assert!(other.credential_grants()?.is_empty());
        // LF-13: the stored secret never reaches a log line or run event.
        tracing::info!(target: "nodin::test", leaked = %secret.as_str(), "deliberate attempt to log the secret");
        let log = std::fs::read_to_string(root.path().join("logs/cli.log"))?;
        assert!(log.contains("credential used") && log.contains("deliberate attempt"));
        assert!(!log.contains(secret.as_str()));
        let events = serde_json::to_string(&other.run_events(run["id"].as_str().unwrap(), 0, 1000)?)?;
        assert!(!events.contains(secret.as_str()));
        for name in ["nodin-rust.sqlite","nodin-rust.sqlite-wal"] {
            if let Ok(bytes) = std::fs::read(root.path().join(name)) {
                assert!(!bytes.windows(secret.len()).any(|w| w==secret.as_bytes()));
            }
        }
        Ok(())
    }.await;
    engine.delete_credential("disposable").await.unwrap();
    assert!(engine.credentials().unwrap().is_empty());
    result.unwrap();
    // LF-14: credential changes are audited, never with the secret value.
    let audit = engine.audit_events(None, 1000).unwrap();
    for action in [
        "credential.created",
        "credential.replaced",
        "credential.deleted",
    ] {
        assert!(
            audit.iter().any(|a| a["action"] == action),
            "missing {action}"
        );
    }
    assert!(!audit.iter().any(|a| a.to_string().contains("replacement")));
}
