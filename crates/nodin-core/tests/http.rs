use nodin_core::{Engine, Workflow};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
async fn server(response: String) -> (String, tokio::task::JoinHandle<String>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        loop {
            let mut buffer = [0u8; 4096];
            let count = stream.read(&mut buffer).await.unwrap();
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..count]);
            if let Some(end) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&bytes[..end]).to_lowercase();
                let length = headers
                    .lines()
                    .find_map(|line| {
                        line.strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                if bytes.len() >= end + 4 + length {
                    break;
                }
            }
        }
        let _ = stream.write_all(response.as_bytes()).await;
        String::from_utf8(bytes).unwrap()
    });
    (origin, task)
}
fn workflow(url: &str, method: &str) -> Workflow {
    serde_json::from_value(json!({"schemaVersion":1,"id":"http","name":"HTTP","nodes":[{"id":"request","type":"http.request","parameters":{"url":url,"method":method,"json":{"message":"hello"}}}]})).unwrap()
}
#[tokio::test]
async fn real_http_requires_explicit_matching_grant_and_is_revocable() {
    let (origin, task) = server(
        "HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}".into(),
    )
    .await;
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::open(dir.path()).unwrap();
    e.save(&workflow(&format!("{origin}/data"), "POST"))
        .unwrap();
    assert_eq!(
        e.run("http", Value::Null).await.unwrap()["status"],
        "failed"
    );
    e.grant_http("http", &origin, &["GET".into()]).unwrap();
    assert_eq!(
        e.run("http", Value::Null).await.unwrap()["status"],
        "failed"
    );
    e.grant_http("http", &origin, &["POST".into()]).unwrap();
    let result = e.run("http", Value::Null).await.unwrap();
    assert_eq!(result["status"], "succeeded", "{result}");
    assert_eq!(result["nodes"]["request"]["output"]["json"]["ok"], true);
    let received = task.await.unwrap();
    assert!(received.starts_with("POST /data HTTP/1.1"));
    assert!(received.contains("{\"message\":\"hello\"}"));
    e.revoke_http("http").unwrap();
    assert!(e.http_grants().unwrap().is_empty());
    assert_eq!(
        e.run("http", Value::Null).await.unwrap()["status"],
        "failed"
    );
}
#[tokio::test]
async fn redirects_and_large_responses_are_rejected() {
    for response in ["HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", "HTTP/1.1 200 OK\r\nContent-Length: 1048577\r\nConnection: close\r\n\r\n"] {
        let (origin,task)=server(response.into()).await;let dir=tempfile::tempdir().unwrap();let e=Engine::open(dir.path()).unwrap();
        e.save(&workflow(&origin,"GET")).unwrap();e.grant_http("http",&origin,&["GET".into()]).unwrap();
        let result=e.run("http",Value::Null).await.unwrap();assert_eq!(result["status"],"failed");let error=result["error"].as_str().unwrap();assert!(error.contains("redirect")||error.contains("1 MiB"),"{error}");task.await.unwrap();
    }
}
#[tokio::test]
async fn stale_wrong_origin_and_credential_urls_are_denied() {
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::open(dir.path()).unwrap();
    e.save(&workflow("http://127.0.0.1:1", "GET")).unwrap();
    e.grant_http("http", "http://127.0.0.1:2", &["GET".into()])
        .unwrap();
    assert!(e.run("http", Value::Null).await.unwrap()["error"]
        .as_str()
        .unwrap()
        .contains("outside"));
    e.save(&workflow("http://127.0.0.1:2", "GET")).unwrap();
    assert!(e.run("http", Value::Null).await.unwrap()["error"]
        .as_str()
        .unwrap()
        .contains("stale"));
    assert!(e
        .grant_http("http", "https://user:password@example.com", &["GET".into()])
        .is_err());
    assert!(e
        .grant_http("http", "https://example.com/path", &["GET".into()])
        .is_err());
    assert!(e
        .grant_http("http", "file:///tmp", &["GET".into()])
        .is_err());
}
