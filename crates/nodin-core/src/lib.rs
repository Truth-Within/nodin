//! NodusWithin shared execution core. No desktop or JavaScript runtime dependency.
use anyhow::{bail, Context, Result};
use fs2::FileExt;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The built-in node types (version 1), in catalogue order. Kept for API
/// compatibility; the registry ([`registry::descriptors`]) is authoritative.
/// Node types offered for new nodes: version 1 under its bare name (as
/// before versioning), later versions as `kind@version`.
pub fn types() -> Vec<String> {
    registry::descriptors()
        .map(|d| {
            if d.version == 1 {
                d.kind.to_owned()
            } else {
                d.type_id()
            }
        })
        .collect()
}
mod control;
mod credentials;
mod doctor;
pub mod executor;
pub mod expr;
mod filesystem;
mod grants;
mod http;
mod plugins;
pub mod portable;
mod recovery;
pub mod registry;
mod schema;
pub mod trust;
mod workflows;
pub use plugins::Plugin;
pub use schema::SCHEMA_VERSION;
pub type SecretString = zeroize::Zeroizing<String>;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub parameters: Value,
    #[serde(default)]
    pub retry: Retry,
    /// Per-node time limit in seconds (inherits the run deadline when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<f64>,
    #[serde(default)]
    pub position: Value,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Retry {
    #[serde(default = "one")]
    pub attempts: u32,
    #[serde(default = "backoff")]
    pub backoff: f64,
}
fn one() -> u32 {
    1
}
fn backoff() -> f64 {
    0.2
}
impl Default for Retry {
    fn default() -> Self {
        Self {
            attempts: 1,
            backoff: 0.2,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Edge {
    pub from: String,
    pub to: String,
    #[serde(default = "out")]
    pub port: String,
}
fn out() -> String {
    "out".into()
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Workflow {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub connections: Vec<Edge>,
    #[serde(default)]
    pub variables: Value,
    #[serde(default)]
    pub settings: Value,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}
pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}
pub fn home() -> PathBuf {
    std::env::var_os("NODIN_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(
                std::env::var_os("HOME")
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .unwrap_or_else(|| ".".into()),
            )
            .join(".nodin")
        })
}
pub fn validate(w: &Workflow) -> Result<Vec<String>> {
    if w.schema_version != 1
        || w.id.is_empty()
        || w.id.len() > 120
        || w.nodes.is_empty()
        || w.nodes.len() > 500
        || w.connections.len() > 2000
    {
        bail!("Invalid workflow schema, identifier or graph size")
    }
    let ids: BTreeSet<_> = w.nodes.iter().map(|n| n.id.clone()).collect();
    if ids.len() != w.nodes.len() {
        bail!("Duplicate node identifiers")
    }
    let language = executor::workflow_language(w);
    if !(1..=expr::LATEST).contains(&language) {
        bail!(
            "Workflow uses expression language {language}; this nodin supports 1 to {}",
            expr::LATEST
        )
    }
    if !w.settings["strictExpressions"].is_null() && !w.settings["strictExpressions"].is_boolean() {
        bail!("settings.strictExpressions must be true or false")
    }
    if let Some(handler) = w.settings.get("errorWorkflow") {
        if !handler
            .as_str()
            .is_some_and(|h| !h.is_empty() && h.len() <= 120)
            || handler == &json!(w.id)
        {
            bail!("settings.errorWorkflow must name another workflow")
        }
    }
    for n in &w.nodes {
        if n.id.is_empty() || registry::resolve(&n.kind).is_err() {
            bail!("Unsupported node: {} ({})", n.id, n.kind)
        }
        registry::check_parameters(n)?;
        control::check(n).with_context(|| format!("Invalid conditions in node {}", n.id))?;
        if language >= 2 {
            expr::check_syntax(&n.parameters)
                .with_context(|| format!("Invalid expression in node {}", n.id))?;
        }
        if !(1..=10).contains(&n.retry.attempts)
            || !n.retry.backoff.is_finite()
            || !(0.0..=60.0).contains(&n.retry.backoff)
        {
            bail!("Invalid retry policy")
        }
        if n.timeout
            .is_some_and(|t| !t.is_finite() || !(0.01..=86400.0).contains(&t))
        {
            bail!(
                "Node {} timeout must be between 0.01 and 86400 seconds",
                n.id
            )
        }
        if registry::base_kind(&n.kind) == "logic.switch" {
            let mut seen = BTreeSet::new();
            let fallback = n.parameters["fallback"].as_str().unwrap_or("default");
            for case in n.parameters["cases"].as_array().into_iter().flatten() {
                let port = case["port"].as_str().unwrap_or_default();
                let valid = !port.is_empty()
                    && port.len() <= 40
                    && port
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                    && !["out", "error"].contains(&port)
                    && port != fallback;
                if !valid || !seen.insert(port.to_owned()) {
                    bail!("Switch {} case outputs need distinct names (letters, digits, _ or -), other than out, error and the fallback", n.id)
                }
            }
        }
    }
    for e in &w.connections {
        if !ids.contains(&e.from) || !ids.contains(&e.to) {
            bail!("Invalid connection")
        }
        let source = w.nodes.iter().find(|n| n.id == e.from).unwrap();
        if !registry::node_ports(source)?.contains(&e.port) {
            if e.port == "true" || e.port == "false" {
                bail!("Conditional ports require a logic.if source")
            }
            bail!("Node {} has no output named {}", e.from, e.port)
        }
    }
    let mut done = BTreeSet::new();
    let mut order = vec![];
    while done.len() < ids.len() {
        let next = w.nodes.iter().find(|n| {
            !done.contains(&n.id)
                && w.connections
                    .iter()
                    .filter(|e| e.to == n.id)
                    .all(|e| done.contains(&e.from))
        });
        match next {
            Some(n) => {
                done.insert(n.id.clone());
                order.push(n.id.clone());
            }
            None => bail!("Workflow contains a cycle"),
        }
    }
    executor::loop_owners(w)?;
    Ok(order)
}
#[derive(Clone)]
pub struct Engine {
    db: Arc<Mutex<Connection>>,
    pub root: PathBuf,
    /// Recorded as the actor of audit events and as `created_by` of grants.
    actor: Arc<str>,
}
impl Engine {
    /// Open (creating or migrating) the state database under `root`.
    ///
    /// Refuses a database with a newer schema than [`SCHEMA_VERSION`] without
    /// changing it, and backs an existing database up before migrating it.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        std::fs::create_dir_all(root.as_ref())?;
        // Separate database until an explicit, verified prototype migration exists.
        let db = schema::open_database(root.as_ref())?;
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            root: root.as_ref().to_owned(),
            actor: Arc::from("engine"),
        })
    }
    /// Name the client (for example `desktop` or `cli`) recorded in audit events.
    pub fn with_actor(mut self, actor: &str) -> Self {
        self.actor = Arc::from(actor);
        self
    }
    pub fn save(&self, w: &Workflow) -> Result<Value> {
        let expanded = self.expand_plugins(w)?;
        validate(&expanded)?;
        let body = serde_json::to_string(w)?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let v: i64 = tx.query_row(
            "SELECT COALESCE(MAX(version),0)+1 FROM versions WHERE id=?",
            [&w.id],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO workflows VALUES(?,?,?)",
            params![w.id, body, v],
        )?;
        tx.execute("INSERT INTO versions VALUES(?,?,?)", params![w.id, v, body])?;
        // Grants follow capability uses, not the exact definition (ADR-005).
        grants::reconcile(&tx, &self.actor, &expanded)?;
        tx.commit()?;
        Ok(json!({"id":w.id,"version":v}))
    }
    pub fn workflow(&self, id: &str) -> Result<Workflow> {
        let text: String = self
            .db
            .lock()
            .unwrap()
            .query_row("SELECT body FROM workflows WHERE id=?", [id], |r| r.get(0))
            .context("Workflow not found")?;
        Ok(serde_json::from_str(&text)?)
    }
    pub fn list(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut stmt = db.prepare("SELECT body,version FROM workflows ORDER BY id")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        rows.map(|r| {
            let (body, version) = r?;
            let w: Workflow = serde_json::from_str(&body)?;
            Ok(json!({"id":w.id,"name":w.name,"version":version}))
        })
        .collect()
    }
    pub fn runs(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut s = db.prepare("SELECT body FROM runs ORDER BY created DESC LIMIT 100")?;
        let rows = s.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
    }
    fn checkpoint(&self, r: &Value) -> Result<()> {
        self.db.lock().unwrap().execute(
            "INSERT OR REPLACE INTO runs VALUES(?,?,?,?,?)",
            params![
                r["id"].as_str(),
                r["workflow_id"].as_str(),
                r["status"].as_str(),
                r.to_string(),
                r["created"].as_f64()
            ],
        )?;
        Ok(())
    }
    pub fn run_record(&self, id: &str) -> Result<Value> {
        let body: String = self
            .db
            .lock()
            .unwrap()
            .query_row("SELECT body FROM runs WHERE id=?", [id], |r| r.get(0))
            .context("Execution not found")?;
        Ok(serde_json::from_str(&body)?)
    }
    pub async fn run(&self, id: &str, input: Value) -> Result<Value> {
        self.start_run(id, input, None).await
    }
    pub async fn approve(&self, id: &str) -> Result<Value> {
        let _lease = self.lock_run(id)?;
        let mut r = self.run_record(id)?;
        if r["status"] != "waiting_approval" {
            bail!("Only a waiting approval can be approved")
        }
        let w: Workflow = serde_json::from_value(r["workflow"].clone())
            .context("This historical execution has no resumable workflow snapshot")?;
        validate(&w)?;
        trust::ensure_usable(&self.db.lock().unwrap(), &w)?;
        registry::check_pins(&r)?;
        let node = r["waitingNode"]
            .as_str()
            .context("Missing approval node")?
            .to_owned();
        let mut approval = json!({"node":node,"at":now()});
        if let Some(scope) = r["waitingScope"].as_str() {
            approval["scope"] = json!(scope);
        }
        r["approvals"]
            .as_array_mut()
            .context("Missing approval history")?
            .push(approval);
        r["status"] = json!("running");
        r.as_object_mut().unwrap().remove("waitingNode");
        r.as_object_mut().unwrap().remove("waitingScope");
        r.as_object_mut().unwrap().remove("finished");
        let changed = self.db.lock().unwrap().execute(
            "UPDATE runs SET status='running',body=? WHERE id=? AND status='waiting_approval'",
            params![r.to_string(), id],
        )?;
        if changed != 1 {
            bail!("Execution was already claimed by another client")
        }
        self.execute_run(w, r["input"].clone(), r).await
    }
    pub fn cancel(&self, id: &str) -> Result<Value> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let body: String = tx
            .query_row("SELECT body FROM runs WHERE id=?", [id], |row| row.get(0))
            .context("Execution not found")?;
        let mut record: Value = serde_json::from_str(&body)?;
        let status = record["status"].as_str().unwrap_or_default();
        let waiting = status == "waiting_approval" || executor::WAIT_STATUSES.contains(&status);
        if status != "running" && !waiting {
            bail!("Only running or waiting executions can be cancelled")
        }
        tx.execute(
            "INSERT OR IGNORE INTO cancellations VALUES(?,?)",
            params![id, now()],
        )?;
        if waiting {
            record["status"] = json!("cancelled");
            record["finished"] = json!(now());
            for key in ["waitingNode", "waitingScope", "wait"] {
                record.as_object_mut().unwrap().remove(key);
            }
            // Loops and sub-workflows paused inside stay "running" while waiting.
            executor::mark_running(&mut record["nodes"], "cancelled");
            tx.execute(
                "UPDATE runs SET status='cancelled',body=? WHERE id=?",
                params![record.to_string(), id],
            )?;
        }
        tx.commit()?;
        Ok(json!({"id":id,"status":"cancellation_requested"}))
    }
    fn cancellation_requested(&self, id: &str) -> Result<bool> {
        Ok(self.db.lock().unwrap().query_row(
            "SELECT COUNT(*) FROM cancellations WHERE id=?",
            [id],
            |row| row.get::<_, i64>(0),
        )? > 0)
    }
    async fn wait_for_cancellation(&self, id: &str) -> Result<()> {
        loop {
            if self.cancellation_requested(id)? {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    fn finish_run(&self, record: &mut Value) -> Result<()> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let cancelled: i64 = tx.query_row(
            "SELECT COUNT(*) FROM cancellations WHERE id=?",
            [record["id"].as_str()],
            |row| row.get(0),
        )?;
        if cancelled > 0 {
            record["status"] = json!("cancelled");
            for key in ["waitingNode", "waitingScope", "wait"] {
                record.as_object_mut().unwrap().remove(key);
            }
            executor::mark_running(&mut record["nodes"], "cancelled");
        }
        tx.execute(
            "UPDATE runs SET status=?,body=? WHERE id=?",
            params![
                record["status"].as_str(),
                record.to_string(),
                record["id"].as_str()
            ],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn schedule(&self, id: &str, interval: f64) -> Result<Value> {
        self.workflow(id)?;
        if !interval.is_finite() || !(1.0..=31536000.0).contains(&interval) {
            bail!("Invalid interval")
        }
        self.db.lock().unwrap().execute(
            "INSERT OR REPLACE INTO schedules VALUES(?,?,?)",
            params![id, interval, now() + interval],
        )?;
        Ok(json!({"id":id,"interval":interval}))
    }
    pub fn unschedule(&self, id: &str) -> Result<Value> {
        let removed = self
            .db
            .lock()
            .unwrap()
            .execute("DELETE FROM schedules WHERE id=?", [id])?;
        Ok(json!({"id":id,"removed":removed>0}))
    }
    pub fn stop_service(&self) -> Result<Value> {
        if self.lock_service().is_ok() {
            return Ok(json!({"status":"not_running"}));
        }
        self.db
            .lock()
            .unwrap()
            .execute("INSERT OR REPLACE INTO service_control VALUES(1,1)", [])?;
        Ok(json!({"status":"stop_requested","mode":"after_current_execution"}))
    }
    fn stopping(&self) -> Result<bool> {
        Ok(self.db.lock().unwrap().query_row(
            "SELECT COUNT(*) FROM service_control WHERE id=1 AND stop=1",
            [],
            |r| r.get::<_, i64>(0),
        )? > 0)
    }
    pub fn lock_service(&self) -> Result<File> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.root.join("rust-engine.lock"))?;
        file.try_lock_exclusive()
            .context("Background engine already running")?;
        Ok(file)
    }
    pub async fn serve(&self) -> Result<()> {
        let _lock = self.lock_service()?;
        self.db
            .lock()
            .unwrap()
            .execute("DELETE FROM service_control", [])?;
        loop {
            if self.stopping()? {
                return Ok(());
            }
            let due: Vec<String> = {
                let mut db = self.db.lock().unwrap();
                let tx = db.transaction()?;
                let ids = {
                    let mut s = tx.prepare("SELECT id FROM schedules WHERE next<=?")?;
                    let rows = s.query_map([now()], |r| r.get(0))?;
                    rows.collect::<rusqlite::Result<Vec<String>>>()?
                };
                for id in &ids {
                    tx.execute(
                        "UPDATE schedules SET next=?+interval WHERE id=?",
                        params![now(), id],
                    )?;
                }
                tx.commit()?;
                ids
            };
            for id in due {
                if self.stopping()? {
                    return Ok(());
                }
                if let Err(e) = self.run(&id, json!({"scheduled":true})).await {
                    eprintln!("Scheduled execution failed: {e}");
                }
            }
            tokio::select! {_ = tokio::time::sleep(Duration::from_millis(100))=>{},_ = tokio::signal::ctrl_c()=>return Ok(())}
        }
    }
}
