//! The node registry (ADR-001): one descriptor per node type and version.
//!
//! A descriptor declares everything the engine, the grant model, the CLI and
//! the editor need to know about a node type: its version, parameter and output
//! schemas, output ports, the capabilities it uses and its handler. Execution,
//! validation and grant fingerprints all go through this table.
//!
//! Adding a built-in node: add a descriptor (and handler) to the family module
//! that owns it (`builtin` below, `filesystem.rs` or `http.rs`). A new family
//! module also needs one entry in [`FAMILIES`].
//!
//! Workflows name a type without a version (`data.set`) or with one
//! (`data.set@1`). Unversioned types resolve to version 1, which behaves exactly
//! as before the registry existed. Run records pin the resolved `type@version`
//! of every node (`nodeTypes`), so resumed runs keep the version they started
//! with.
use super::*;
use std::{future::Future, pin::Pin};

/// A capability a node type may use. Descriptors cannot raise their own
/// privileges: each capability still needs an explicit grant (ADR-005), and the
/// grant fingerprint is computed from these declarations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    /// Reads (or, with `write`, creates in) the folder named by the node's
    /// `folder` parameter (alias; `default` when absent).
    Folder { write: bool },
    /// Sends HTTP requests to the origin of the node's `url` parameter.
    Http,
    /// Sends the stored credential named by the node's `credential` parameter.
    Credential,
}

impl Capability {
    pub fn family(self) -> &'static str {
        match self {
            Capability::Folder { .. } => "fs",
            Capability::Http => "net",
            Capability::Credential => "credential",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Capability::Folder { write: false } => "fs.read",
            Capability::Folder { write: true } => "fs.write",
            Capability::Http => "net.http",
            Capability::Credential => "credential.use",
        }
    }
}

/// What a node's handler receives.
pub struct NodeContext<'a> {
    pub engine: &'a Engine,
    pub workflow: &'a Workflow,
    pub node: &'a Node,
    /// The node's input: the workflow input or its live parents' outputs.
    pub data: &'a Value,
    /// Expression environment (`input`, `nodes`, `variables`, and in
    /// language 2 also `vars` and `run`; `item`/`index` inside loops).
    pub env: &'a Value,
    /// Expression language and limits for this run.
    pub options: &'a expr::Options,
    /// Live inputs as `(parent node id, value)`, in connection order.
    pub inputs: &'a [(String, Value)],
}

/// How the executor treats a node beyond calling its handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// Output goes to every port.
    Plain,
    /// The output is `{port, value, ...}`: `value` goes only to `port`,
    /// the whole output to `out`.
    Routing,
    /// Runs its `body` sub-graph once per item (engine-owned).
    Loop,
    /// Runs a pinned version of another workflow (engine-owned).
    Subworkflow,
    /// Pauses the run until resumed (engine-owned).
    Wait,
    /// Sets a run variable (engine-owned).
    SetVariable,
}

/// Marks an error that retrying cannot fix: invalid parameters, a missing or
/// narrower grant, an expression error, a revoked plugin. Errors without this
/// marker (network failures, timeouts, I/O interruptions) are retryable.
#[derive(Debug)]
pub struct Permanent(pub String);
impl std::fmt::Display for Permanent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Permanent {}

/// A non-retryable error.
pub fn permanent(message: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(Permanent(message.into()))
}
/// Mark an existing error as non-retryable, keeping its message.
pub fn make_permanent(e: anyhow::Error) -> anyhow::Error {
    if is_retryable(&e) {
        permanent(format!("{e:#}"))
    } else {
        e
    }
}
/// Whether retrying could help (no [`Permanent`] marker in the chain).
pub fn is_retryable(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Permanent>().is_none()
        && e.chain().all(|c| !c.is::<Permanent>())
        && crate::budget::find(e).is_none()
}

/// A node's parameters with expressions resolved; resolution errors are
/// permanent.
pub fn params(ctx: &NodeContext<'_>) -> Result<Value> {
    expr::resolve(&ctx.node.parameters, ctx.env, ctx.options).map_err(make_permanent)
}

/// Output ports a node may connect from: its descriptor's ports, `error`,
/// and for `logic.switch` the configured case ports plus the fallback.
pub fn node_ports(node: &Node) -> Result<Vec<String>> {
    let d = resolve(&node.kind)?;
    let mut ports: Vec<String> = d.ports.iter().map(|p| p.to_string()).collect();
    if d.kind == "logic.switch" {
        for case in node.parameters["cases"].as_array().into_iter().flatten() {
            if let Some(p) = case["port"].as_str() {
                ports.push(p.to_string());
            }
        }
        ports.push(
            node.parameters["fallback"]
                .as_str()
                .unwrap_or("default")
                .to_string(),
        );
    }
    ports.push("error".into());
    Ok(ports)
}

pub type NodeFuture<'a> = Pin<Box<dyn Future<Output = Result<Value>> + Send + 'a>>;

/// Executes one node. Implementations must not perform any access that their
/// descriptor does not declare; scoped access goes through the engine, which
/// checks grants.
pub trait NodeHandler: Send + Sync {
    fn execute<'a>(&'a self, ctx: NodeContext<'a>) -> NodeFuture<'a>;
}

/// A handler backed by a plain function.
pub struct FnHandler(pub for<'a> fn(NodeContext<'a>) -> NodeFuture<'a>);
impl NodeHandler for FnHandler {
    fn execute<'a>(&'a self, ctx: NodeContext<'a>) -> NodeFuture<'a> {
        (self.0)(ctx)
    }
}

pub struct NodeDescriptor {
    pub kind: &'static str,
    pub version: u32,
    pub title: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    /// Output ports, in display order. Ordinary nodes have `["out"]`.
    pub ports: &'static [&'static str],
    pub capabilities: &'static [Capability],
    /// The engine pauses before this node until it is approved.
    pub pauses_for_approval: bool,
    pub flow: Flow,
    /// JSON Schema (supported subset, see [`check`]) for `parameters`.
    pub parameters: fn() -> Value,
    /// JSON Schema describing the output (documentation only).
    pub output: fn() -> Value,
    pub handler: &'static dyn NodeHandler,
}

impl NodeDescriptor {
    pub fn type_id(&self) -> String {
        format!("{}@{}", self.kind, self.version)
    }
    pub fn describe(&self) -> Value {
        json!({
            "type": self.kind,
            "version": self.version,
            "id": self.type_id(),
            "title": self.title,
            "category": self.category,
            "description": self.description,
            "ports": self.ports,
            "capabilities": self.capabilities.iter().map(|c| c.name()).collect::<Vec<_>>(),
            "pausesForApproval": self.pauses_for_approval,
            "parameters": (self.parameters)(),
            "output": (self.output)(),
        })
    }
}

/// Every family module's descriptors.
const FAMILIES: &[&[NodeDescriptor]] = &[
    builtin::NODES,
    filesystem::NODES,
    http::NODES,
    control::NODES,
];

pub fn descriptors() -> impl Iterator<Item = &'static NodeDescriptor> {
    FAMILIES.iter().flat_map(|f| f.iter())
}

/// Markdown reference for every built-in node type, generated from the
/// descriptors (DE-1). `docs/workflow-engine/node-reference.md` is this output;
/// a test keeps it current.
pub fn reference_markdown() -> String {
    let mut out = String::from(
        "# Built-in node reference\n\n<!-- Generated by `n3n nodes docs` from the node registry. Do not edit by hand. -->\n\n",
    );
    out.push_str(&format!(
        "Expression language versions supported: 1 (legacy paths) to {EXPRESSION_LANGUAGE}. Unversioned types resolve to `@1`.\n\n| Type | Title | Category | Ports | Capabilities |\n|---|---|---|---|---|\n"
    ));
    for d in descriptors() {
        let caps: Vec<&str> = d.capabilities.iter().map(|c| c.name()).collect();
        out.push_str(&format!(
            "| [`{}`](#{}) | {} | {} | {} | {} |\n",
            d.type_id(),
            d.type_id().replace(['.', '@'], "").to_lowercase(),
            d.title,
            d.category,
            d.ports.join(", "),
            if caps.is_empty() {
                "none".into()
            } else {
                caps.join(", ")
            }
        ));
    }
    for d in descriptors() {
        out.push_str(&format!(
            "\n## {}\n\n**{}** ({}). {}\n\n",
            d.type_id(),
            d.title,
            d.category,
            d.description
        ));
        if d.pauses_for_approval {
            out.push_str(
                "The run pauses in `waiting_approval` before this node until it is approved.\n\n",
            );
        }
        let schema = (d.parameters)();
        let required: Vec<&str> = schema["required"]
            .as_array()
            .map(|r| r.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        match schema["properties"].as_object() {
            Some(props) if !props.is_empty() => {
                out.push_str("| Parameter | Required | Schema |\n|---|---|---|\n");
                for (name, p) in props {
                    let mut p = p.clone();
                    let title = p.as_object_mut().and_then(|o| o.remove("title"));
                    let title = title.as_ref().and_then(Value::as_str).unwrap_or("");
                    out.push_str(&format!(
                        "| `{name}`{} | {} | `{}` |\n",
                        if title.is_empty() {
                            String::new()
                        } else {
                            format!(" ({title})")
                        },
                        if required.contains(&name.as_str()) {
                            "yes"
                        } else {
                            "no"
                        },
                        serde_json::to_string(&p)
                            .unwrap_or_default()
                            .replace('|', "\\|")
                    ));
                }
            }
            _ => out.push_str("No parameters.\n"),
        }
        out.push_str(&format!(
            "\nOutput schema: `{}`\n",
            serde_json::to_string(&(d.output)())
                .unwrap_or_default()
                .replace('|', "\\|")
        ));
    }
    out
}

/// Split `kind@version`; an unversioned kind means version 1.
pub fn parse_kind(kind: &str) -> Result<(&str, u32)> {
    match kind.rsplit_once('@') {
        None => Ok((kind, 1)),
        Some((base, version)) => {
            let v: u32 = version
                .parse()
                .ok()
                .filter(|v| *v > 0)
                .with_context(|| format!("Invalid node type version: {kind}"))?;
            Ok((base, v))
        }
    }
}

/// The descriptor for a node type, `kind` or `kind@version`.
pub fn resolve(kind: &str) -> Result<&'static NodeDescriptor> {
    let (base, version) = parse_kind(kind)?;
    descriptors()
        .find(|d| d.kind == base && d.version == version)
        .with_context(|| format!("Unsupported node type: {kind}"))
}

/// The base kind of a node (`data.set@1` → `data.set`), for callers that only
/// care about the family.
pub fn base_kind(kind: &str) -> &str {
    kind.rsplit_once('@').map(|(b, _)| b).unwrap_or(kind)
}

/// `{node id: "type@version"}` for a (plugin-expanded) workflow.
pub fn pin(workflow: &Workflow) -> Result<Value> {
    let mut pins = serde_json::Map::new();
    for n in &workflow.nodes {
        pins.insert(n.id.clone(), json!(resolve(&n.kind)?.type_id()));
    }
    Ok(Value::Object(pins))
}

/// One use of a capability by a node, as recorded in a grant.
pub(crate) struct CapabilityUse {
    pub family: &'static str,
    /// The grant alias this use belongs to; `None` when the use could reach any
    /// grant of its family (an HTTP URL computed at run time).
    pub alias: Option<String>,
    pub detail: Value,
}

/// The canonical description of an HTTP request node used by both HTTP and
/// credential grants.
fn http_detail(d: &NodeDescriptor, node: &Node) -> Value {
    json!({
        "type": d.type_id(),
        "node": node.id,
        "method": node.parameters.get("method").cloned().unwrap_or(json!("GET")),
        "url": node.parameters["url"],
        "credential": node.parameters["credential"],
    })
}

/// The capability uses a node declares. Nodes whose type is unknown declare
/// none (validation rejects them before anything runs).
pub(crate) fn uses(node: &Node) -> Vec<CapabilityUse> {
    let Ok(d) = resolve(&node.kind) else {
        return vec![];
    };
    let mut out = vec![];
    for cap in d.capabilities {
        match *cap {
            Capability::Folder { write } => {
                let alias = grants::node_folder(node).to_string();
                out.push(CapabilityUse {
                    family: "fs",
                    detail: json!({
                        "type": d.type_id(),
                        "node": node.id,
                        "folder": alias,
                        "path": node.parameters["path"],
                        "write": write,
                    }),
                    alias: Some(alias),
                });
            }
            Capability::Http => out.push(CapabilityUse {
                family: "net",
                alias: grants::literal_origin(&node.parameters["url"]),
                detail: http_detail(d, node),
            }),
            Capability::Credential => {
                if let Some(id) = node.parameters["credential"].as_str() {
                    out.push(CapabilityUse {
                        family: "credential",
                        alias: Some(id.to_string()),
                        detail: http_detail(d, node),
                    });
                }
            }
        }
    }
    out
}

/// Whether a value is a run-time expression (`{{ … }}`); expressions are
/// accepted wherever a parameter is expected and checked at run time.
fn is_expression(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.starts_with("{{") && s.ends_with("}}"))
}

/// Check `value` against a JSON Schema. Supported keywords: `type` (string or
/// list), `properties`, `required`, `enum`, `minimum`, `maximum`,
/// `exclusiveMinimum`, `minLength`, `maxLength`, `items`, `maxItems` and
/// `additionalProperties: false`. Unknown keywords are ignored. Expression
/// strings satisfy any schema.
pub fn check(schema: &Value, value: &Value, path: &str) -> Result<()> {
    if is_expression(value) {
        return Ok(());
    }
    if let Some(t) = schema.get("type") {
        let allowed: Vec<&str> = match t {
            Value::String(s) => vec![s.as_str()],
            Value::Array(a) => a.iter().filter_map(|v| v.as_str()).collect(),
            _ => vec![],
        };
        let ok = allowed.iter().any(|t| match *t {
            "string" => value.is_string(),
            "number" => value.is_number(),
            "integer" => value.as_f64().is_some_and(|f| f.fract() == 0.0),
            "boolean" => value.is_boolean(),
            "object" => value.is_object(),
            "array" => value.is_array(),
            "null" => value.is_null(),
            _ => true,
        });
        if !ok {
            bail!("{path} must be {}", allowed.join(" or "))
        }
    }
    if let Some(options) = schema.get("enum").and_then(Value::as_array) {
        if !options.contains(value) {
            bail!("{path} must be one of {}", Value::Array(options.clone()))
        }
    }
    if let Some(n) = value.as_f64() {
        if schema["minimum"].as_f64().is_some_and(|m| n < m)
            || schema["maximum"].as_f64().is_some_and(|m| n > m)
            || schema["exclusiveMinimum"].as_f64().is_some_and(|m| n <= m)
        {
            bail!("{path} is out of range")
        }
    }
    if let Some(s) = value.as_str() {
        let len = s.chars().count() as u64;
        if schema["minLength"].as_u64().is_some_and(|m| len < m)
            || schema["maxLength"].as_u64().is_some_and(|m| len > m)
        {
            bail!("{path} has an invalid length")
        }
    }
    if let Some(items) = value.as_array() {
        if schema["maxItems"]
            .as_u64()
            .is_some_and(|m| items.len() as u64 > m)
        {
            bail!("{path} has too many items")
        }
        if let Some(item_schema) = schema.get("items") {
            for (i, item) in items.iter().enumerate() {
                check(item_schema, item, &format!("{path}[{i}]"))?;
            }
        }
    }
    if let Some(object) = value.as_object() {
        let properties = schema.get("properties").and_then(Value::as_object);
        if let Some(required) = schema.get("required").and_then(Value::as_array) {
            for key in required.iter().filter_map(Value::as_str) {
                if !object.contains_key(key) {
                    bail!("{path}.{key} is required")
                }
            }
        }
        for (key, v) in object {
            match properties.and_then(|p| p.get(key)) {
                Some(s) => check(s, v, &format!("{path}.{key}"))?,
                None if schema["additionalProperties"] == json!(false) => {
                    bail!("{path}.{key} is not a known parameter")
                }
                None => {}
            }
        }
    }
    Ok(())
}

/// Check a node's parameters against its descriptor.
pub fn check_parameters(node: &Node) -> Result<()> {
    let d = resolve(&node.kind)?;
    let params = if node.parameters.is_null() {
        json!({})
    } else {
        node.parameters.clone()
    };
    check(&(d.parameters)(), &params, "parameters")
        .with_context(|| format!("Invalid parameters for node {} ({})", node.id, node.kind))
}

/// Version of the expression language (`{{ path }}` lookups) this engine
/// evaluates. Runs record it next to their node-type pins (DE-2).
pub const EXPRESSION_LANGUAGE: u64 = expr::LATEST;

/// Refuse to continue a run whose pins this engine cannot honour: an
/// expression-language version newer than [`EXPRESSION_LANGUAGE`] or a pinned
/// node type that is not registered. Called before approval or resume change
/// any state. Records written before pinning default to version 1.
pub(crate) fn check_pins(record: &Value) -> Result<()> {
    let language = record["expressionLanguage"].as_u64().unwrap_or(1);
    if language > EXPRESSION_LANGUAGE {
        bail!(
            "This execution was created with expression language version {language}, newer than this nodin supports ({EXPRESSION_LANGUAGE}). Use a newer nodin release to continue it"
        )
    }
    if let Some(pins) = record["nodeTypes"].as_object() {
        for pin in pins.values() {
            resolve(pin.as_str().context("Invalid node type pin")?)?;
        }
    }
    Ok(())
}

/// Data, logic and flow nodes: pure functions of their input and parameters.
mod builtin {
    use super::*;

    fn any() -> Value {
        json!({})
    }
    fn no_parameters() -> Value {
        json!({"type": "object", "properties": {}})
    }

    fn pass_through(ctx: NodeContext<'_>) -> NodeFuture<'_> {
        Box::pin(async move { Ok(ctx.data.clone()) })
    }
    fn set(ctx: NodeContext<'_>) -> NodeFuture<'_> {
        Box::pin(async move { Ok(params(&ctx)?["value"].clone()) })
    }
    fn condition(ctx: NodeContext<'_>) -> NodeFuture<'_> {
        Box::pin(async move {
            let p = params(&ctx)?;
            Ok(json!({"condition": p["left"] == p["equals"], "value": ctx.data}))
        })
    }
    fn map(ctx: NodeContext<'_>) -> NodeFuture<'_> {
        Box::pin(async move {
            let p = params(&ctx)?;
            let items = p["items"]
                .as_array()
                .ok_or_else(|| permanent("Map requires items array"))?;
            if items.len() > 10000 {
                return Err(permanent("Map limit exceeded"));
            };
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let mut e = ctx.env.clone();
                e["item"] = item.clone();
                out.push(
                    expr::resolve(&ctx.node.parameters["template"], &e, ctx.options)
                        .map_err(make_permanent)?,
                );
            }
            Ok(json!(out))
        })
    }
    fn delay(ctx: NodeContext<'_>) -> NodeFuture<'_> {
        Box::pin(async move {
            let s = params(&ctx)?["seconds"]
                .as_f64()
                .ok_or_else(|| permanent("Delay requires seconds"))?;
            if !s.is_finite() || !(0.0..=86400.0).contains(&s) {
                return Err(permanent("Invalid delay"));
            };
            tokio::time::sleep(Duration::from_secs_f64(s)).await;
            Ok(ctx.data.clone())
        })
    }
    fn fail(ctx: NodeContext<'_>) -> NodeFuture<'_> {
        Box::pin(async move {
            let p = params(&ctx)?;
            let message = p["message"]
                .as_str()
                .unwrap_or("Requested failure")
                .to_string();
            // Retryable unless configured otherwise, as before classification.
            if p["retryable"] == json!(false) {
                return Err(permanent(message));
            }
            bail!("{message}")
        })
    }

    static PASS: FnHandler = FnHandler(pass_through);
    static SET: FnHandler = FnHandler(set);
    static IF: FnHandler = FnHandler(condition);
    static MAP: FnHandler = FnHandler(map);
    static DELAY: FnHandler = FnHandler(delay);
    static FAIL: FnHandler = FnHandler(fail);

    const OUT: &[&str] = &["out"];

    pub(crate) const NODES: &[NodeDescriptor] = &[
        NodeDescriptor {
            kind: "trigger.manual",
            version: 1,
            title: "Manual trigger",
            category: "Triggers",
            description: "Starts the workflow with the input given to the run.",
            ports: OUT,
            capabilities: &[],
            pauses_for_approval: false,
            flow: Flow::Plain,
            parameters: no_parameters,
            output: any,
            handler: &PASS,
        },
        NodeDescriptor {
            kind: "data.identity",
            version: 1,
            title: "Pass through",
            category: "Data",
            description: "Outputs its input unchanged.",
            ports: OUT,
            capabilities: &[],
            pauses_for_approval: false,
            flow: Flow::Plain,
            parameters: no_parameters,
            output: any,
            handler: &PASS,
        },
        NodeDescriptor {
            kind: "data.set",
            version: 1,
            title: "Set value",
            category: "Data",
            description: "Outputs the configured value (expressions allowed).",
            ports: OUT,
            capabilities: &[],
            pauses_for_approval: false,
            flow: Flow::Plain,
            parameters: || json!({"type": "object", "properties": {"value": {"title": "Value"}}}),
            output: any,
            handler: &SET,
        },
        NodeDescriptor {
            kind: "data.map",
            version: 1,
            title: "Map items",
            category: "Data",
            description: "Applies a template to each item of a list (at most 10,000).",
            ports: OUT,
            capabilities: &[],
            pauses_for_approval: false,
            flow: Flow::Plain,
            parameters: || {
                json!({"type": "object", "properties": {
                    "items": {"title": "Items", "type": "array", "maxItems": 10000},
                    "template": {"title": "Template"}
                }})
            },
            output: || json!({"type": "array"}),
            handler: &MAP,
        },
        NodeDescriptor {
            kind: "logic.if",
            version: 1,
            title: "If / else",
            category: "Logic",
            description: "Compares two values and continues on the true or false output.",
            ports: &["true", "false", "out"],
            capabilities: &[],
            pauses_for_approval: false,
            flow: Flow::Plain,
            parameters: || {
                json!({"type": "object", "properties": {
                    "left": {"title": "Left value"},
                    "equals": {"title": "Equals"}
                }})
            },
            output: || {
                json!({"type": "object", "properties": {
                    "condition": {"type": "boolean"}, "value": {}
                }})
            },
            handler: &IF,
        },
        NodeDescriptor {
            kind: "flow.delay",
            version: 1,
            title: "Delay",
            category: "Flow",
            description: "Waits for a number of seconds (at most one day).",
            ports: OUT,
            capabilities: &[],
            pauses_for_approval: false,
            flow: Flow::Plain,
            parameters: || {
                json!({"type": "object", "properties": {
                    "seconds": {"title": "Seconds", "type": "number", "minimum": 0, "maximum": 86400}
                }})
            },
            output: any,
            handler: &DELAY,
        },
        NodeDescriptor {
            kind: "flow.fail",
            version: 1,
            title: "Fail",
            category: "Flow",
            description: "Stops the run with an error message.",
            ports: OUT,
            capabilities: &[],
            pauses_for_approval: false,
            flow: Flow::Plain,
            parameters: || {
                json!({"type": "object", "properties": {
                    "message": {"title": "Message", "type": "string"},
                    "retryable": {"title": "Retryable", "type": "boolean"}
                }})
            },
            output: any,
            handler: &FAIL,
        },
        NodeDescriptor {
            kind: "flow.approval",
            version: 1,
            title: "Approval",
            category: "Flow",
            description: "Pauses the run until a person approves it, then passes its input on.",
            ports: OUT,
            capabilities: &[],
            pauses_for_approval: true,
            flow: Flow::Plain,
            parameters: no_parameters,
            output: any,
            handler: &PASS,
        },
    ];
}

/// Whether re-running a node after an interruption cannot repeat an external
/// effect: nodes without capabilities, folder reads, and HTTP requests with a
/// safe method (GET, HEAD, OPTIONS). Used to decide automatic recovery (H1).
pub fn idempotent(node: &crate::Node) -> bool {
    let Ok(d) = resolve(&node.kind) else {
        return false;
    };
    d.capabilities.iter().all(|c| match c {
        Capability::Folder { write } => !write,
        Capability::Credential => true,
        Capability::Http => {
            let method = node.parameters["method"].as_str().unwrap_or("GET");
            ["GET", "HEAD", "OPTIONS"].contains(&method.to_ascii_uppercase().as_str())
        }
    })
}
