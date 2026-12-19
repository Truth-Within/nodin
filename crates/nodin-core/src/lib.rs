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

pub const TYPES: &[&str] = &[
    "trigger.manual",
    "data.identity",
    "data.set",
    "data.map",
    "logic.if",
    "flow.delay",
    "flow.fail",
    "flow.approval",
    "file.read",
    "file.create",
    "file.list",
    "file.mkdir",
    "http.request",
];
mod credentials;
mod filesystem;
mod http;
mod plugins;
mod recovery;
mod workflows;
pub use plugins::Plugin;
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
    for n in &w.nodes {
        if n.id.is_empty() || !TYPES.contains(&n.kind.as_str()) {
            bail!("Unsupported node: {} ({})", n.id, n.kind)
        }
        if !(1..=10).contains(&n.retry.attempts)
            || !n.retry.backoff.is_finite()
            || !(0.0..=60.0).contains(&n.retry.backoff)
        {
            bail!("Invalid retry policy")
        }
    }
    for e in &w.connections {
        if !ids.contains(&e.from)
            || !ids.contains(&e.to)
            || !["out", "true", "false"].contains(&e.port.as_str())
        {
            bail!("Invalid connection")
        }
        if e.port != "out" && w.nodes.iter().find(|n| n.id == e.from).unwrap().kind != "logic.if" {
            bail!("Conditional ports require a logic.if source")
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
    Ok(order)
}
#[derive(Clone)]
pub struct Engine {
    db: Arc<Mutex<Connection>>,
    pub root: PathBuf,
}
impl Engine {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        std::fs::create_dir_all(root.as_ref())?;
        // Separate database until an explicit, verified prototype migration exists.
        let db = Connection::open(root.as_ref().join("nodin-rust.sqlite"))?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
          CREATE TABLE IF NOT EXISTS migrations(version INTEGER PRIMARY KEY);
          INSERT OR IGNORE INTO migrations VALUES(1);
          CREATE TABLE IF NOT EXISTS workflows(id TEXT PRIMARY KEY,body TEXT NOT NULL,version INTEGER NOT NULL);
          CREATE TABLE IF NOT EXISTS versions(id TEXT,version INTEGER,body TEXT,PRIMARY KEY(id,version));
          CREATE TABLE IF NOT EXISTS runs(id TEXT PRIMARY KEY,workflow_id TEXT,status TEXT,body TEXT,created REAL);
          CREATE TABLE IF NOT EXISTS schedules(id TEXT PRIMARY KEY,interval REAL,next REAL);
          CREATE TABLE IF NOT EXISTS plugins(id TEXT PRIMARY KEY,body TEXT);
          CREATE TABLE IF NOT EXISTS service_control(id INTEGER PRIMARY KEY,stop INTEGER NOT NULL);
          INSERT OR IGNORE INTO migrations VALUES(2);
          CREATE TABLE IF NOT EXISTS cancellations(id TEXT PRIMARY KEY,requested REAL NOT NULL);
          INSERT OR IGNORE INTO migrations VALUES(3);
          CREATE TABLE IF NOT EXISTS file_grants(id TEXT PRIMARY KEY,workflow TEXT NOT NULL,root TEXT NOT NULL,writable INTEGER NOT NULL);
          INSERT OR IGNORE INTO migrations VALUES(4);
          CREATE TABLE IF NOT EXISTS http_grants(id TEXT PRIMARY KEY,workflow TEXT NOT NULL,origin TEXT NOT NULL,methods TEXT NOT NULL);
          INSERT OR IGNORE INTO migrations VALUES(5);
          CREATE TABLE IF NOT EXISTS local_settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
          CREATE TABLE IF NOT EXISTS credentials(id TEXT PRIMARY KEY,store_key TEXT NOT NULL UNIQUE);
          CREATE TABLE IF NOT EXISTS credential_grants(workflow TEXT NOT NULL,credential TEXT NOT NULL,definition TEXT NOT NULL,PRIMARY KEY(workflow,credential));
          INSERT OR IGNORE INTO migrations VALUES(6);")?;
        db.execute(
            "INSERT OR IGNORE INTO local_settings VALUES('credential_profile',?)",
            [uuid::Uuid::new_v4().to_string()],
        )?;
        Ok(Self {
            db: Arc::new(Mutex::new(db)),
            root: root.as_ref().to_owned(),
        })
    }
    pub fn save(&self, w: &Workflow) -> Result<Value> {
        self.validate_workflow(w)?;
        let body = serde_json::to_string(w)?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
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
        let w = self.expand_plugins(&self.workflow(id)?)?;
        validate(&w)?;
        let run_id = uuid::Uuid::new_v4().to_string();
        let _lease = self.lock_run(&run_id)?;
        let r = json!({"id":run_id,"workflow_id":id,"created":now(),"status":"running","nodes":{},"workflow":w,"input":input,"approvals":[]});
        self.checkpoint(&r)?;
        self.execute_run(w, input, r).await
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
        let node = r["waitingNode"]
            .as_str()
            .context("Missing approval node")?
            .to_owned();
        r["approvals"]
            .as_array_mut()
            .context("Missing approval history")?
            .push(json!({"node":node,"at":now()}));
        r["status"] = json!("running");
        r.as_object_mut().unwrap().remove("waitingNode");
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
        if !["running", "waiting_approval"].contains(&status) {
            bail!("Only running or waiting executions can be cancelled")
        }
        tx.execute(
            "INSERT OR IGNORE INTO cancellations VALUES(?,?)",
            params![id, now()],
        )?;
        if status == "waiting_approval" {
            record["status"] = json!("cancelled");
            record["finished"] = json!(now());
            record.as_object_mut().unwrap().remove("waitingNode");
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
            record.as_object_mut().unwrap().remove("waitingNode");
            for node in record["nodes"].as_object_mut().unwrap().values_mut() {
                if node["status"] == "running" {
                    node["status"] = json!("cancelled");
                }
            }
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
    async fn execute_run(&self, w: Workflow, input: Value, mut r: Value) -> Result<Value> {
        let order = validate(&w)?;
        let run_id = r["id"].as_str().context("Missing execution id")?.to_owned();
        let seconds = w.settings["timeout"]
            .as_f64()
            .unwrap_or(3600.0)
            .clamp(0.01, 86400.0);
        let work = async {
            for nid in order {
                if r["nodes"][&nid]["status"] == "succeeded"
                    || r["nodes"][&nid]["status"] == "skipped"
                {
                    continue;
                }
                let n = w.nodes.iter().find(|n| n.id == nid).unwrap();
                let incoming: Vec<_> = w.connections.iter().filter(|e| e.to == nid).collect();
                let live: Vec<Value> = incoming
                    .iter()
                    .filter_map(|e| {
                        let parent = &r["nodes"][&e.from];
                        if parent["status"] != "succeeded" {
                            return None;
                        }
                        if e.port != "out"
                            && parent["output"]["condition"].as_bool() != Some(e.port == "true")
                        {
                            return None;
                        }
                        Some(parent["output"].clone())
                    })
                    .collect();
                if !incoming.is_empty() && live.is_empty() {
                    r["nodes"][&nid] = json!({"status":"skipped"});
                    self.checkpoint(&r)?;
                    continue;
                }
                if n.kind == "flow.approval"
                    && !r["approvals"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|a| a["node"] == nid)
                {
                    r["status"] = json!("waiting_approval");
                    r["waitingNode"] = json!(nid);
                    return Ok::<(), anyhow::Error>(());
                }
                let data = if incoming.is_empty() {
                    input.clone()
                } else if live.len() == 1 {
                    live[0].clone()
                } else {
                    json!(live)
                };
                let env = json!({"input":data,"nodes":r["nodes"].as_object().unwrap().iter().map(|(k,v)|(k.clone(),v["output"].clone())).collect::<BTreeMap<_,_>>(),"variables":w.variables});
                let mut last = None;
                for attempt in 1..=n.retry.attempts {
                    r["nodes"][&nid] = json!({"status":"running","attempts":attempt});
                    self.checkpoint(&r)?;
                    let result = if n.kind.starts_with("file.") {
                        self.execute_file(&w, n, &env).await
                    } else if n.kind == "http.request" {
                        self.execute_http(&w, n, &env).await
                    } else {
                        execute(n, &data, &env).await
                    };
                    match result {
                        Ok(v) => {
                            if v.to_string().len() > 4 * 1024 * 1024 {
                                bail!("Node output exceeds 4 MiB")
                            };
                            r["nodes"][&nid] =
                                json!({"status":"succeeded","output":v,"attempts":attempt});
                            last = None;
                            break;
                        }
                        Err(e) => {
                            last = Some(e);
                            if attempt < n.retry.attempts {
                                tokio::time::sleep(Duration::from_secs_f64(
                                    (n.retry.backoff * 2f64.powi(attempt as i32 - 1)).min(60.0),
                                ))
                                .await;
                            }
                        }
                    }
                }
                if let Some(e) = last {
                    r["nodes"][&nid]["status"] = json!("failed");
                    r["nodes"][&nid]["error"] = json!(e.to_string());
                    return Err(e);
                }
                self.checkpoint(&r)?;
            }
            r["status"] = json!("succeeded");
            Ok(())
        };
        let outcome = tokio::select! {
            result = tokio::time::timeout(Duration::from_secs_f64(seconds), work) => Some(result),
            cancelled = self.wait_for_cancellation(&run_id) => {cancelled?; None},
        };
        match outcome {
            None => {
                r["status"] = json!("cancelled");
            }
            Some(result) => match result {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    r["status"] = json!("failed");
                    r["error"] = json!(e.to_string());
                }
                Err(_) => {
                    r["status"] = json!("timed_out");
                    r["error"] = json!("Workflow deadline exceeded");
                }
            },
        }
        if r["status"] == "timed_out" || r["status"] == "cancelled" {
            let terminal = r["status"].clone();
            for (_, n) in r["nodes"].as_object_mut().unwrap() {
                if n["status"] == "running" {
                    n["status"] = terminal.clone();
                }
            }
        }
        r["finished"] = json!(now());
        self.finish_run(&mut r)?;
        Ok(r)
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
    pub fn plugins(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut query = db.prepare("SELECT body FROM plugins ORDER BY id")?;
        let rows = query.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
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
fn resolve(value: &Value, env: &Value) -> Value {
    match value {
        Value::String(s) if s.starts_with("{{") && s.ends_with("}}") => {
            let mut v = env;
            for key in s[2..s.len() - 2].trim().split('.') {
                v = if let Ok(i) = key.parse::<usize>() {
                    &v[i]
                } else {
                    &v[key]
                };
            }
            v.clone()
        }
        Value::Array(a) => Value::Array(a.iter().map(|v| resolve(v, env)).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, v)| (k.clone(), resolve(v, env)))
                .collect(),
        ),
        _ => value.clone(),
    }
}
async fn execute(n: &Node, data: &Value, env: &Value) -> Result<Value> {
    let p = resolve(&n.parameters, env);
    Ok(match n.kind.as_str() {
        "trigger.manual" | "data.identity" | "flow.approval" => data.clone(),
        "data.set" => p["value"].clone(),
        "logic.if" => json!({"condition":p["left"]==p["equals"],"value":data}),
        "data.map" => {
            let items = p["items"].as_array().context("Map requires items array")?;
            if items.len() > 10000 {
                bail!("Map limit exceeded")
            };
            json!(items
                .iter()
                .map(|item| {
                    let mut e = env.clone();
                    e["item"] = item.clone();
                    resolve(&n.parameters["template"], &e)
                })
                .collect::<Vec<_>>())
        }
        "flow.delay" => {
            let s = p["seconds"].as_f64().context("Delay requires seconds")?;
            if !s.is_finite() || !(0.0..=86400.0).contains(&s) {
                bail!("Invalid delay")
            };
            tokio::time::sleep(Duration::from_secs_f64(s)).await;
            data.clone()
        }
        "flow.fail" => bail!("{}", p["message"].as_str().unwrap_or("Requested failure")),
        _ => bail!("Unsupported integration"),
    })
}
