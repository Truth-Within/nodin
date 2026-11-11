use super::*;
use reqwest::{Client, Method, Url};
const LIMIT: usize = 1024 * 1024;
fn parsed_url(text: &str) -> Result<Url> {
    let url = Url::parse(text).context("Invalid HTTP URL")?;
    if !["http", "https"].contains(&url.scheme())
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        bail!("HTTP URL requires http/https, a host, and no embedded credentials or fragment")
    }
    Ok(url)
}
impl Engine {
    pub fn grant_http(&self, id: &str, origin: &str, methods: &[String]) -> Result<Value> {
        let url = parsed_url(origin)?;
        if url.path() != "/" || url.query().is_some() {
            bail!("Grant requires an origin only: scheme://host[:port]")
        }
        if methods.is_empty()
            || methods.iter().any(|method| {
                !["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"]
                    .contains(&method.as_str())
            })
        {
            bail!("Specify explicit supported uppercase HTTP methods")
        }
        let workflow = self.expand_plugins(&self.workflow(id)?)?;
        validate(&workflow)?;
        let origin = url.origin().ascii_serialization();
        self.db.lock().unwrap().execute(
            "INSERT OR REPLACE INTO http_grants VALUES(?,?,?,?)",
            params![
                id,
                serde_json::to_string(&workflow)?,
                origin,
                serde_json::to_string(methods)?
            ],
        )?;
        Ok(json!({"workflow":id,"origin":origin,"methods":methods,"boundToDefinition":true}))
    }
    pub fn revoke_http(&self, id: &str) -> Result<Value> {
        let count = self
            .db
            .lock()
            .unwrap()
            .execute("DELETE FROM http_grants WHERE id=?", [id])?;
        Ok(json!({"workflow":id,"revoked":count>0}))
    }
    pub fn http_grants(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut query = db.prepare("SELECT id,origin,methods FROM http_grants ORDER BY id")?;
        let rows = query.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        rows.map(|row|{let(id,origin,methods)=row?;Ok(json!({"workflow":id,"origin":origin,"methods":serde_json::from_str::<Value>(&methods)?}))}).collect()
    }
    pub(crate) async fn execute_http(
        &self,
        workflow: &Workflow,
        node: &Node,
        env: &Value,
    ) -> Result<Value> {
        let (definition, origin, methods): (String, String, String) = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT workflow,origin,methods FROM http_grants WHERE id=?",
                [&workflow.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .context("HTTP access denied: grant an origin and methods explicitly")?;
        if definition != serde_json::to_string(workflow)? {
            bail!("HTTP grant is stale: review the changed workflow again")
        }
        let p = resolve(&node.parameters, env);
        if p.as_object()
            .context("HTTP parameters must be an object")?
            .keys()
            .any(|k| !["url", "method", "json", "timeout", "credential"].contains(&k.as_str()))
        {
            bail!("Unsupported HTTP parameter; custom headers are not implemented")
        }
        let url = parsed_url(p["url"].as_str().context("HTTP request requires url")?)?;
        let method = p["method"].as_str().unwrap_or("GET");
        if url.origin().ascii_serialization() != origin
            || !serde_json::from_str::<Vec<String>>(&methods)?
                .iter()
                .any(|m| m == method)
        {
            bail!("HTTP destination or method is outside the grant")
        }
        let seconds = p["timeout"].as_f64().unwrap_or(30.0);
        if !seconds.is_finite() || !(0.01..=300.0).contains(&seconds) {
            bail!("HTTP timeout must be between 0.01 and 300 seconds")
        }
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs_f64(seconds))
            .connect_timeout(Duration::from_secs(10))
            .build()?;
        let secret = if let Some(reference) = node.parameters.get("credential") {
            let id = reference
                .as_str()
                .context("Credential reference must be a literal id")?;
            if url.scheme() != "https"
                && !matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "::1"))
            {
                bail!("Credentials require HTTPS (numeric loopback allowed for local services)")
            }
            Some(self.credential_for(workflow, id).await?)
        } else {
            None
        };
        let mut request = client.request(Method::from_bytes(method.as_bytes())?, url);
        if let Some(secret) = &secret {
            request = request.bearer_auth(secret.as_str());
        }
        if let Some(body) = p.get("json") {
            let body = serde_json::to_vec(body)?;
            if body.len() > LIMIT {
                bail!("HTTP request body exceeds 1 MiB")
            }
            request = request
                .header("content-type", "application/json")
                .body(body);
        }
        let mut response = request
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("HTTP request failed: {}", e.without_url()))?;
        let status = response.status();
        if status.is_redirection() {
            bail!("HTTP redirect refused; grant and request the destination explicitly")
        }
        if !status.is_success() {
            bail!("HTTP status {}", status.as_u16())
        }
        if response.content_length().is_some_and(|n| n > LIMIT as u64) {
            bail!("HTTP response exceeds 1 MiB")
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| anyhow::anyhow!("HTTP body failed: {}", e.without_url()))?
        {
            if bytes.len() + chunk.len() > LIMIT {
                bail!("HTTP response exceeds 1 MiB")
            }
            bytes.extend_from_slice(&chunk);
        }
        let mut text = String::from_utf8(bytes).context("HTTP response is not UTF-8")?;
        if let Some(secret) = &secret {
            // Also redact JSON-escaped representations before the raw text is persisted.
            let escaped = serde_json::to_string(secret.as_str())?;
            text = text
                .replace(&escaped[1..escaped.len() - 1], "[REDACTED]")
                .replace(secret.as_str(), "[REDACTED]");
        }
        let parsed = serde_json::from_str::<Value>(&text).ok();
        Ok(json!({"status":status.as_u16(),"text":text,"json":parsed}))
    }
}
