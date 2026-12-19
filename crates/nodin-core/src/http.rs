use super::*;
use reqwest::{Client, Method, Url};
const LIMIT: usize = 1024 * 1024;
pub(crate) fn parsed_url(text: &str) -> Result<Url> {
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
    pub(crate) async fn execute_http(
        &self,
        workflow: &Workflow,
        node: &Node,
        env: &Value,
        options: &expr::Options,
    ) -> Result<Value> {
        let p = expr::resolve(&node.parameters, env, options).map_err(registry::make_permanent)?;
        if p.as_object()
            .context("HTTP parameters must be an object")?
            .keys()
            .any(|k| !["url", "method", "json", "timeout", "credential"].contains(&k.as_str()))
        {
            bail!("Unsupported HTTP parameter; custom headers are not implemented")
        }
        let url = parsed_url(p["url"].as_str().context("HTTP request requires url")?)?;
        let method = p["method"].as_str().unwrap_or("GET");
        let origin = url.origin().ascii_serialization();
        let granted = self.workflow_grants(workflow, "net")?;
        if granted.is_empty() {
            bail!("HTTP access denied: grant an origin and methods explicitly")
        }
        let grant = granted
            .into_iter()
            .find(|g| g.alias == origin)
            .context("HTTP destination or method is outside the grant")?;
        self.ensure_current(workflow, &grant, "HTTP")?;
        if !grant.scope["methods"]
            .as_array()
            .is_some_and(|methods| methods.iter().any(|m| m == method))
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
            .map_err(|e| transient(format!("HTTP request failed: {}", e.without_url())))?;
        let status = response.status();
        if status.is_redirection() {
            bail!("HTTP redirect refused; grant and request the destination explicitly")
        }
        if !status.is_success() {
            let code = status.as_u16();
            // Server errors, 408 and 429 may succeed later; other client errors will not.
            if status.is_server_error() || code == 408 || code == 429 {
                return Err(transient(format!("HTTP status {code}")));
            }
            bail!("HTTP status {code}")
        }
        if response.content_length().is_some_and(|n| n > LIMIT as u64) {
            bail!("HTTP response exceeds 1 MiB")
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| transient(format!("HTTP body failed: {}", e.without_url())))?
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

use registry::{Capability, Flow, FnHandler, NodeContext, NodeDescriptor, NodeFuture};

/// Marks an HTTP failure that a retry may fix (network errors, 5xx, 408, 429).
#[derive(Debug)]
struct Transient(String);
impl std::fmt::Display for Transient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Transient {}
fn transient(message: String) -> anyhow::Error {
    anyhow::Error::new(Transient(message))
}

fn run_http(ctx: NodeContext<'_>) -> NodeFuture<'_> {
    Box::pin(async move {
        ctx.engine
            .execute_http(ctx.workflow, ctx.node, ctx.env, ctx.options)
            .await
            // Everything except a transient failure is permanent: grants,
            // parameters, limits and 4xx responses do not fix themselves.
            .map_err(|e| {
                if e.downcast_ref::<Transient>().is_some() {
                    e
                } else {
                    registry::make_permanent(e)
                }
            })
    })
}
static HTTP: FnHandler = FnHandler(run_http);

/// Scoped HTTP. Needs an origin grant, and a credential grant when it sends one.
pub(crate) const NODES: &[NodeDescriptor] = &[NodeDescriptor {
    kind: "http.request",
    version: 1,
    title: "HTTP request",
    category: "Network",
    description: "Sends an HTTP or HTTPS request to a granted origin and returns status, text and JSON. Redirects are refused; bodies are limited to 1 MiB.",
    ports: &["out"],
    capabilities: &[Capability::Http, Capability::Credential],
    pauses_for_approval: false,
    flow: Flow::Plain,
    parameters: || {
        json!({"type": "object", "properties": {
            "url": {"title": "URL", "type": "string", "minLength": 1},
            "method": {"title": "Method", "type": "string", "minLength": 1},
            "json": {"title": "JSON body"},
            "timeout": {"title": "Timeout seconds", "type": "number", "minimum": 0.01, "maximum": 300},
            "credential": {"title": "Credential", "type": "string", "minLength": 1}
        }})
    },
    output: || {
        json!({"type": "object", "properties": {
            "status": {"type": "integer"}, "text": {"type": "string"}, "json": {}
        }})
    },
    handler: &HTTP,
}];
