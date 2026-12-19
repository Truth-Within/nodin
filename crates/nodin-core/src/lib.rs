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
pub mod budget;
mod control;
mod credentials;
mod doctor;
pub mod executor;
pub mod expr;
mod filesystem;
mod grants;
mod http;
pub mod jobs;
pub mod logging;
pub mod maintenance;
mod plugins;
pub mod portable;
mod recovery;
pub mod registry;
mod schema;
mod service;
pub mod store;
pub mod trust;
mod workflows;
pub use maintenance::restore;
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
    budget::check(w)?;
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
    /// Re-read and compare every checkpoint (tests; `NODIN_VERIFY_CHECKPOINTS=1`).
    verify: bool,
    /// Checkpoint statistics, when recording (benchmarks).
    stats: Option<Arc<Mutex<Vec<store::CheckpointStat>>>>,
    /// Executor identity for job claims and leases (ADR-004).
    owner: Arc<str>,
    /// Lease length in seconds; heartbeats renew it every third.
    lease_seconds: f64,
    /// Node handlers running at once in this process, across all runs.
    slots: Arc<tokio::sync::Semaphore>,
    /// In-process cancellation signals (the database stays the authority).
    signals: Arc<Mutex<BTreeMap<String, Arc<tokio::sync::Notify>>>>,
    /// Dropped with the last clone: stops the WAL maintenance thread.
    _alive: Arc<()>,
}

impl Engine {
    /// Open (creating or migrating) the state database under `root`.
    ///
    /// Refuses a database with a newer schema than [`SCHEMA_VERSION`] without
    /// changing it, and backs an existing database up before migrating it.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let created = !root.as_ref().exists();
        std::fs::create_dir_all(root.as_ref())?;
        // The home is the trust boundary between local clients and the
        // service (ADR-004 as amended in H1): owner-only on Unix.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if created {
                std::fs::set_permissions(root.as_ref(), std::fs::Permissions::from_mode(0o700))?;
            }
        }
        let _ = created;
        // Separate database until an explicit, verified prototype migration exists.
        let db = schema::open_database(root.as_ref())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in [
                "nodin-rust.sqlite",
                "nodin-rust.sqlite-wal",
                "nodin-rust.sqlite-shm",
            ] {
                let path = root.as_ref().join(file);
                if let Ok(meta) = std::fs::metadata(&path) {
                    if meta.permissions().mode() & 0o077 != 0 {
                        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
                    }
                }
            }
        }
        let engine = Self {
            db: Arc::new(Mutex::new(db)),
            root: root.as_ref().to_owned(),
            actor: Arc::from("engine"),
            verify: std::env::var("NODIN_VERIFY_CHECKPOINTS").is_ok_and(|v| v == "1"),
            stats: None,
            owner: Arc::from(format!(
                "{}:{}:{}",
                jobs::host(),
                std::process::id(),
                &uuid::Uuid::new_v4().simple().to_string()[..8]
            )),
            lease_seconds: std::env::var("NODIN_LEASE_SECONDS")
                .ok()
                .and_then(|v| v.parse::<f64>().ok())
                .map_or(jobs::DEFAULT_LEASE_SECONDS, |s| s.clamp(0.3, 3600.0)),
            slots: Arc::new(tokio::sync::Semaphore::new(budget::GLOBAL_CONCURRENCY)),
            signals: Arc::default(),
            _alive: Arc::new(()),
        };
        schema::wal_maintenance(&engine.root, Arc::downgrade(&engine._alive));
        // Runs stored before H1 as whole bodies become pieces (lossless,
        // resumable: each row converts in its own verified transaction).
        engine.convert_legacy_runs()?;
        Ok(engine)
    }
    /// Re-read every checkpoint and panic if it differs (test aid).
    pub fn with_verified_checkpoints(mut self) -> Self {
        self.verify = true;
        self
    }
    /// Record checkpoint sizes and durations (benchmarks, LF-3).
    pub fn with_checkpoint_stats(mut self) -> Self {
        self.stats = Some(Arc::default());
        self
    }
    /// Checkpoint statistics recorded so far.
    pub fn checkpoint_stats(&self) -> Vec<store::CheckpointStat> {
        self.stats
            .as_ref()
            .map(|s| s.lock().unwrap().clone())
            .unwrap_or_default()
    }
    /// Use a shorter or longer lease (tests; the default is 30 s).
    pub fn with_lease_seconds(mut self, seconds: f64) -> Self {
        self.lease_seconds = seconds.clamp(0.3, 3600.0);
        self
    }
    /// Allow `n` node handlers at once in this engine (default
    /// [`budget::GLOBAL_CONCURRENCY`]).
    pub fn with_global_concurrency(mut self, n: usize) -> Self {
        self.slots = Arc::new(tokio::sync::Semaphore::new(n.clamp(1, 256)));
        self
    }
    /// This engine's executor identity.
    pub fn owner(&self) -> &str {
        &self.owner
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
    /// The 100 most recent runs, newest first (full records).
    pub fn runs(&self) -> Result<Vec<Value>> {
        self.runs_page(None, 100, None)
    }
    /// A page of run records, newest first, older than `before` (the
    /// `created` time of the last run of the previous page, and its id to
    /// break ties). No overall cap: page until a short page comes back.
    pub fn runs_page(
        &self,
        before: Option<(f64, String)>,
        limit: usize,
        workflow: Option<&str>,
    ) -> Result<Vec<Value>> {
        let limit = limit.clamp(1, 500) as i64;
        let db = self.db.lock().unwrap();
        let ids: Vec<String> = {
            let (at, id) = before.unwrap_or((f64::INFINITY, String::new()));
            let at = if at.is_finite() { at } else { f64::MAX };
            let mut s = db.prepare(
                "SELECT id FROM runs WHERE (created<? OR (created=? AND id<?))
                 AND (? IS NULL OR workflow_id=?) ORDER BY created DESC, id DESC LIMIT ?",
            )?;
            let rows = s.query_map(params![at, at, id, workflow, workflow, limit], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        ids.iter().map(|id| self.load_run(&db, id)).collect()
    }
    pub fn run_record(&self, id: &str) -> Result<Value> {
        let db = self.db.lock().unwrap();
        self.load_run(&db, id)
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
        let job = self.claim_run(&r, "waiting_approval", "approve", None, |tx| {
            Self::append_event(tx, id, "run.approved", Some(&node), &json!({}))
        })?;
        let input = r["input"].clone();
        self.under_lease(job, id.to_owned(), self.execute_run(w, input, r))
            .await
    }
    /// Atomically move a run from `prior` to `running` (its record already
    /// updated in `r`), store it and claim a job for it. `job` reuses a job
    /// this engine already claimed (service execution).
    pub(crate) fn claim_run(
        &self,
        r: &Value,
        prior: &str,
        kind: &str,
        job: Option<String>,
        extra: impl FnOnce(&Connection) -> Result<()>,
    ) -> Result<String> {
        let id = r["id"].as_str().context("Missing execution id")?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE runs SET status='running' WHERE id=? AND status=?",
            params![id, prior],
        )?;
        if changed != 1 {
            bail!("Execution was already claimed by another client")
        }
        self.write_all(&tx, r)?;
        let job = match job {
            Some(job) => job,
            None => self.claim_inline(&tx, id, kind)?,
        };
        extra(&tx)?;
        tx.commit()?;
        Ok(job)
    }
    pub fn cancel(&self, id: &str) -> Result<Value> {
        {
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let mut record = self.load_run(&tx, id)?;
            let status = record["status"].as_str().unwrap_or_default().to_owned();
            let waiting = status == "waiting_approval"
                || status == "queued"
                || executor::WAIT_STATUSES.contains(&status.as_str());
            if status != "running" && !waiting {
                bail!("Only queued, running or waiting executions can be cancelled")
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
                self.write_all(&tx, &record)?;
                tx.execute(
                    "UPDATE wakeups SET state='cancelled', detail='run cancelled' WHERE run_id=? AND state IN('pending','fired')",
                    [id],
                )?;
                tx.execute(
                    "UPDATE jobs SET state='cancelled', finished=? WHERE run_id=? AND state='queued'",
                    params![now(), id],
                )?;
                Self::append_event(&tx, id, "run.cancelled", None, &json!({"from": status}))?;
            } else {
                Self::append_event(&tx, id, "run.cancel_requested", None, &json!({}))?;
            }
            tx.commit()?;
        }
        if let Some(signal) = self.signals.lock().unwrap().get(id) {
            signal.notify_waiters();
        }
        Ok(json!({"id":id,"status":"cancellation_requested"}))
    }
    fn cancellation_requested(&self, id: &str) -> Result<bool> {
        Ok(self.db.lock().unwrap().query_row(
            "SELECT COUNT(*) FROM cancellations WHERE id=?",
            [id],
            |row| row.get::<_, i64>(0),
        )? > 0)
    }
    /// Resolve when cancellation of `id` is requested: at once for this
    /// process (notification), within 250 ms for another process (the
    /// database row is the authority).
    async fn wait_for_cancellation(&self, id: &str) -> Result<()> {
        let signal = self
            .signals
            .lock()
            .unwrap()
            .entry(id.to_owned())
            .or_default()
            .clone();
        let result = async {
            loop {
                let notified = signal.notified();
                if self.cancellation_requested(id)? {
                    return Ok(());
                }
                tokio::select! {
                    _ = notified => {},
                    _ = tokio::time::sleep(Duration::from_millis(250)) => {},
                }
            }
        }
        .await;
        self.signals.lock().unwrap().remove(id);
        result
    }
    fn finish_run(&self, record: &mut Value) -> Result<()> {
        let id = record["id"]
            .as_str()
            .context("Missing execution id")?
            .to_owned();
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        self.check_lease(&tx, &id)?;
        let cancelled: i64 = tx.query_row(
            "SELECT COUNT(*) FROM cancellations WHERE id=?",
            [&id],
            |row| row.get(0),
        )?;
        if cancelled > 0 {
            record["status"] = json!("cancelled");
            for key in ["waitingNode", "waitingScope", "wait"] {
                record.as_object_mut().unwrap().remove(key);
            }
            executor::mark_running(&mut record["nodes"], "cancelled");
        }
        self.write_all(&tx, record)?;
        let status = record["status"].as_str().unwrap_or_default().to_owned();
        if status == "waiting_timer" {
            let wait = &record["wait"];
            tx.execute(
                "INSERT OR IGNORE INTO wakeups(id,kind,run_id,wait_id,due_at,state,created) VALUES(?,'wait',?,?,?,'pending',?)",
                params![
                    uuid::Uuid::new_v4().to_string(),
                    id,
                    wait["id"].as_str(),
                    wait["dueAt"].as_f64(),
                    now()
                ],
            )?;
            Self::append_event(
                &tx,
                &id,
                "wait.scheduled",
                wait["node"].as_str(),
                &json!({"wait": wait["id"], "dueAt": wait["dueAt"]}),
            )?;
        } else if status == "waiting_event" {
            let wait = &record["wait"];
            Self::append_event(
                &tx,
                &id,
                "wait.started",
                wait["node"].as_str(),
                &json!({"wait": wait["id"], "event": wait["event"]}),
            )?;
        }
        let mut data = json!({"status": status});
        if let Some(code) = record.get("errorCode") {
            data["errorCode"] = code.clone();
        }
        Self::append_event(&tx, &id, &format!("run.{status}"), None, &data)?;
        tx.commit()?;
        Ok(())
    }
}
