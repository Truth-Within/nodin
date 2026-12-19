//! Graph execution (Milestone D).
//!
//! A run executes **frames**. The top-level frame is the workflow itself; a
//! loop iteration is a frame over the loop's body nodes; a sub-workflow is a
//! frame over the child workflow. Every frame keeps its node records inside the
//! one run record, at a JSON pointer:
//!
//! | Frame | Node records at |
//! |---|---|
//! | workflow | `/nodes` |
//! | loop iteration | `<loop node>/frame/nodes` |
//! | sub-workflow | `<sub-workflow node>/child/nodes` |
//!
//! Each node finishes by writing its record and checkpointing the run, so a
//! crash, an approval or a wait can stop anywhere and the next execution
//! continues where it stopped: finished nodes, finished loop iterations and
//! finished sub-workflow nodes are never run again.
//!
//! Routing: a node's output goes to its `out` port. Routing nodes
//! (`logic.if@2`, `logic.switch`) also send their input to exactly one named
//! port. `logic.if@1` keeps its original true/false behaviour. A node that
//! fails with an outgoing `error` connection is recorded as a *handled*
//! failure; only its error port is live, carrying `{error, node, retryable}`,
//! and the run continues.
use super::*;
use anyhow::anyhow;
use registry::{permanent, Flow as Kind, NodeDescriptor};
use serde_json::Map;
use sha2::Digest;
use std::{future::Future, pin::Pin};
use store::Change;

/// Deepest nesting of sub-workflows.
pub const MAX_SUBWORKFLOW_DEPTH: usize = 8;
/// Most loop iterations.
/// Largest total size of a loop's kept iteration results.
const MAX_LOOP_RESULT_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_ITERATIONS: u64 = 10_000;
/// Longest wait (one year).
pub const MAX_WAIT_SECONDS: f64 = 31_536_000.0;
/// Statuses of a run paused on a durable wait.
pub const WAIT_STATUSES: [&str; 2] = ["waiting_timer", "waiting_event"];

/// Escape a node id for use as a JSON pointer segment.
fn segment(id: &str) -> String {
    id.replace('~', "~0").replace('/', "~1")
}
pub(crate) fn node_ptr(frame: &str, id: &str) -> String {
    format!("{frame}/nodes/{}", segment(id))
}
fn at<'a>(r: &'a Value, ptr: &str) -> &'a Value {
    static NULL: Value = Value::Null;
    r.pointer(ptr).unwrap_or(&NULL)
}
/// The value at `ptr`, creating empty objects along the way.
fn at_mut<'a>(r: &'a mut Value, ptr: &str) -> &'a mut Value {
    let mut v = r;
    for part in ptr.split('/').skip(1) {
        let key = part.replace("~1", "/").replace("~0", "~");
        if !v.is_object() {
            *v = json!({});
        }
        v = v.as_object_mut().unwrap().entry(key).or_insert(Value::Null);
    }
    v
}

/// The loop that owns each loop-body node (the innermost loop whose body
/// contains it). Nodes outside every loop are absent. Also checks that loop
/// bodies are closed: a body node may only be reached from the loop's `body`
/// port or from other nodes of the same body.
pub fn loop_owners(w: &Workflow) -> Result<BTreeMap<String, String>> {
    let mut bodies: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for l in &w.nodes {
        if registry::resolve(&l.kind)?.flow != Kind::Loop {
            continue;
        }
        let mut body = BTreeSet::new();
        let mut stack: Vec<String> = w
            .connections
            .iter()
            .filter(|e| e.from == l.id && e.port == "body")
            .map(|e| e.to.clone())
            .collect();
        while let Some(n) = stack.pop() {
            if body.insert(n.clone()) {
                stack.extend(
                    w.connections
                        .iter()
                        .filter(|e| e.from == n)
                        .map(|e| e.to.clone()),
                );
            }
        }
        for n in &body {
            for e in w.connections.iter().filter(|e| &e.to == n) {
                let entry = e.from == l.id && e.port == "body";
                if !entry && !body.contains(&e.from) {
                    bail!(
                        "Loop {} body node {n} is also reached from {} outside the loop; connect outside nodes to the loop's done output",
                        l.id,
                        e.from
                    )
                }
            }
        }
        bodies.insert(l.id.clone(), body);
    }
    let mut owners = BTreeMap::new();
    for n in &w.nodes {
        if let Some((owner, _)) = bodies
            .iter()
            .filter(|(_, body)| body.contains(&n.id))
            .min_by_key(|(_, body)| body.len())
        {
            owners.insert(n.id.clone(), owner.clone());
        }
    }
    Ok(owners)
}

/// Nodes a frame runs, in topological order: those owned by `owner`
/// (`None` = outside every loop).
fn frame_order(
    order: &[String],
    owners: &BTreeMap<String, String>,
    owner: Option<&str>,
) -> Vec<String> {
    order
        .iter()
        .filter(|n| owners.get(*n).map(String::as_str) == owner)
        .cloned()
        .collect()
}

/// Output of a finished frame: the outputs of its terminal nodes (no outgoing
/// connection inside the frame). One terminal gives its value, several an
/// object by node id, none `null`. Skipped terminals are left out.
fn frame_result(r: &Value, frame: &str, w: &Workflow, order: &[String]) -> Value {
    let inside: BTreeSet<&String> = order.iter().collect();
    let mut out = Map::new();
    for id in order {
        let terminal = !w
            .connections
            .iter()
            .any(|e| &e.from == id && inside.contains(&e.to));
        let rec = at(r, &node_ptr(frame, id));
        if terminal && rec["status"] == "succeeded" {
            out.insert(id.clone(), rec["output"].clone());
        }
    }
    match out.len() {
        0 => Value::Null,
        1 => out.into_iter().next().unwrap().1,
        _ => Value::Object(out),
    }
}

/// Whether a node record no longer blocks its children.
fn settled(rec: &Value) -> bool {
    matches!(rec["status"].as_str(), Some("succeeded" | "skipped"))
        || (rec["status"] == "failed" && rec["handled"] == json!(true))
}

/// For each node of a frame, the frame nodes upstream of it.
fn frame_ancestors(f: &Frame<'_>) -> BTreeMap<String, BTreeSet<String>> {
    let inside: BTreeSet<&String> = f.order.iter().collect();
    let mut result: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for nid in &f.order {
        let mut set = BTreeSet::new();
        for e in f.workflow.connections.iter().filter(|e| &e.to == nid) {
            if inside.contains(&e.from) {
                set.insert(e.from.clone());
                if let Some(up) = result.get(&e.from) {
                    set.extend(up.iter().cloned());
                }
            }
        }
        result.insert(nid.clone(), set);
    }
    result
}

/// Set every `running` status under `v` (nested frames included) to `status`.
pub(crate) fn mark_running(nodes: &mut Value, status: &str) {
    // Walk node records and their nested frames only, never user data
    // (outputs, iteration results, wait input or variables).
    let Some(records) = nodes.as_object_mut() else {
        return;
    };
    for rec in records.values_mut() {
        if rec.get("status") == Some(&json!("running")) {
            rec["status"] = json!(status);
        }
        for nested in ["frame", "child"] {
            if let Some(inner) = rec.get_mut(nested).and_then(|f| f.get_mut("nodes")) {
                mark_running(inner, status);
            }
        }
    }
}

/// Expression options of a workflow.
pub(crate) fn options_for(w: &Workflow, language: u64) -> expr::Options {
    expr::Options::language(language, w.settings["strictExpressions"] == json!(true))
}

/// Language a workflow selects (`settings.expressionLanguage`, default 1).
pub fn workflow_language(w: &Workflow) -> u64 {
    w.settings["expressionLanguage"].as_u64().unwrap_or(1)
}

#[derive(Clone)]
struct Frame<'w> {
    workflow: &'w Workflow,
    owners: BTreeMap<String, String>,
    order: Vec<String>,
    /// Pointer to the object holding this frame's `nodes` (`""` = run record).
    path: String,
    /// Pointer to the object holding this workflow frame's `vars`.
    vars: String,
    /// Pointer to the `nodeTypes` pins of this workflow.
    pins: String,
    input: Value,
    /// Extra environment entries (`item`, `index`, `loop`).
    extra: Map<String, Value>,
    /// Outputs of enclosing frames (loop bodies see their workflow's nodes).
    outer: Map<String, Value>,
    /// Prefix that keeps approvals of different iterations apart.
    scope: String,
    /// Inside a loop body: the loop id whose `body` port delivers `item`.
    entry: Option<(String, Value)>,
    options: expr::Options,
    /// Ids of the workflows above this frame (sub-workflow recursion check).
    chain: Vec<String>,
    /// Nodes this frame may run at once (`settings.concurrency`; 1 keeps the
    /// sequential semantics of earlier releases).
    concurrency: usize,
    /// Run-wide budgets (from the top-level workflow).
    limits: budget::Limits,
}

enum Step {
    Output(Value),
    Paused,
}

type Boxed<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;
/// A running node: its id, outcome and duration in milliseconds.
type InFlight<'a> = Pin<Box<dyn Future<Output = (String, Result<Value>, u128)> + Send + 'a>>;

/// What travels along a connection from a settled parent, if anything.
fn route(parent_id: &str, parent: &Value, d: &NodeDescriptor, port: &str) -> Option<Value> {
    match parent["status"].as_str() {
        Some("succeeded") => {}
        Some("failed") if parent["handled"] == json!(true) => {
            return (port == "error").then(|| {
                json!({"error": parent["error"], "node": parent_id, "retryable": parent["retryable"]})
            })
        }
        _ => return None,
    }
    let output = &parent["output"];
    match port {
        "error" => None,
        "out" => Some(output.clone()),
        _ if d.flow == Kind::Routing => (output["port"] == port).then(|| output["value"].clone()),
        // logic.if@1: the whole result goes to the matching branch.
        "true" | "false" => {
            (output["condition"].as_bool() == Some(port == "true")).then(|| output.clone())
        }
        _ => Some(output.clone()),
    }
}

impl Engine {
    /// Execute (or continue) a run from its record.
    pub(crate) async fn execute_run(
        &self,
        w: Workflow,
        input: Value,
        mut r: Value,
    ) -> Result<Value> {
        let order = validate(&w)?;
        let run_id = r["id"].as_str().context("Missing execution id")?.to_owned();
        // Revocation is checked at run time too, including resumed runs.
        trust::ensure_usable(&self.db.lock().unwrap(), &w)?;
        registry::check_pins(&r)?;
        let language = r["expressionLanguage"].as_u64().unwrap_or(1);
        let seconds = w.settings["timeout"]
            .as_f64()
            .unwrap_or(3600.0)
            .clamp(0.01, 86400.0);
        let owners = loop_owners(&w)?;
        let frame = Frame {
            workflow: &w,
            order: frame_order(&order, &owners, None),
            owners,
            path: String::new(),
            vars: String::new(),
            pins: "/nodeTypes".into(),
            input,
            extra: Map::new(),
            outer: Map::new(),
            scope: String::new(),
            entry: None,
            options: options_for(&w, language),
            chain: vec![],
            concurrency: budget::concurrency(&w),
            limits: budget::limits(&w),
        };
        let mut token = None;
        let work = async {
            if self.run_frame(&mut r, &frame, &mut token).await? {
                r["status"] = json!("succeeded");
            }
            Ok::<(), anyhow::Error>(())
        };
        let outcome = tokio::select! {
            result = tokio::time::timeout(Duration::from_secs_f64(seconds), work) => Some(result),
            cancelled = self.wait_for_cancellation(&run_id) => {cancelled?; None},
        };
        match outcome {
            None => r["status"] = json!("cancelled"),
            Some(Ok(Ok(()))) => {}
            Some(Ok(Err(e))) => {
                r["status"] = json!("failed");
                match budget::find(&e).filter(|b| !b.local) {
                    Some(b) => {
                        r["error"] = json!(b.to_string());
                        r["errorCode"] = json!("budget_exceeded");
                        r["budget"] = b.to_json();
                    }
                    None => r["error"] = json!(crate::logging::redact(&e.to_string())),
                }
            }
            Some(Err(_)) => {
                r["status"] = json!("timed_out");
                r["error"] = json!("Workflow deadline exceeded");
                r["errorCode"] = json!("budget_exceeded");
                r["budget"] = json!({"kind": "duration", "limit": seconds, "used": seconds});
            }
        }
        if r["status"] == "timed_out" || r["status"] == "cancelled" {
            let terminal = r["status"].as_str().unwrap().to_owned();
            mark_running(&mut r["nodes"], &terminal);
        }
        r["finished"] = json!(now());
        self.finish_run(&mut r)?;
        if matches!(r["status"].as_str(), Some("failed" | "timed_out")) {
            self.run_error_handler(&w, &mut r).await?;
        }
        if let Some(token) = token {
            // Shown once to the caller that created the wait; only its hash is stored.
            r["waitToken"] = json!(token);
        }
        Ok(r)
    }

    /// Run the workflow's error handler (`settings.errorWorkflow`) once for a
    /// failed or timed-out run. Handler runs never trigger handlers.
    async fn run_error_handler(&self, w: &Workflow, r: &mut Value) -> Result<()> {
        let Some(handler) = w.settings["errorWorkflow"].as_str() else {
            return Ok(());
        };
        if r.get("errorHandlerFor").is_some() || r.get("errorHandler").is_some() {
            return Ok(());
        }
        let failed_node = r["nodes"]
            .as_object()
            .and_then(|n| {
                n.iter()
                    .find(|(_, v)| v["status"] == "failed" && v["handled"] != json!(true))
            })
            .map(|(k, _)| k.clone());
        let input = json!({
            "run": {"id": r["id"], "workflow": r["workflow_id"], "status": r["status"], "error": r["error"]},
            "failedNode": failed_node,
        });
        let outcome = self
            .start_run(
                handler,
                input,
                Some(r["id"].as_str().unwrap_or_default().to_owned()),
            )
            .await;
        r["errorHandler"] = match outcome {
            Ok(h) => json!({"workflow": handler, "run": h["id"], "status": h["status"]}),
            Err(e) => json!({"workflow": handler, "error": e.to_string()}),
        };
        self.checkpoint(r)
    }

    /// Start a new run. `handler_for` marks an error-handler run.
    pub(crate) fn start_run<'a>(
        &'a self,
        id: &'a str,
        input: Value,
        handler_for: Option<String>,
    ) -> Boxed<'a, Value> {
        Box::pin(async move {
            let w = self.expand_plugins(&self.workflow(id)?)?;
            validate(&w)?;
            let run_id = uuid::Uuid::new_v4().to_string();
            let _lock = self.lock_run(&run_id)?;
            let mut r = json!({"id":run_id,"workflow_id":id,"created":now(),"status":"running","nodes":{},"workflow":w,"nodeTypes":registry::pin(&w)?,"expressionLanguage":workflow_language(&w),"input":input,"approvals":[]});
            let kind = if handler_for.is_some() {
                "handler"
            } else {
                "start"
            };
            if let Some(parent) = handler_for {
                r["errorHandlerFor"] = json!(parent);
            }
            // Same protocol as the service: the run and its claimed job are
            // created together, and execution holds the job's lease.
            let job = {
                let mut db = self.db.lock().unwrap();
                let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                self.insert_run(&tx, &r)?;
                let job = self.claim_inline(&tx, &run_id, kind)?;
                Self::append_event(&tx, &run_id, "run.started", None, &json!({"job": job}))?;
                tx.commit()?;
                job
            };
            self.under_lease(job, run_id.clone(), self.execute_run(w, input, r))
                .await
        })
    }

    /// Persist changes and count the checkpoint against the run's budget.
    fn persist(
        &self,
        r: &mut Value,
        limits: &budget::Limits,
        changes: &[Change<'_>],
    ) -> Result<()> {
        budget::charge(r, "checkpoints", 1, limits.checkpoints)?;
        self.checkpoint_changes(r, changes)
    }

    /// Run one frame. `Ok(true)` when it finished, `Ok(false)` when the run
    /// paused (approval or wait).
    ///
    /// A ready queue: a node is ready when every parent inside the frame has
    /// settled (succeeded, skipped, or failed with a handled error). Ready
    /// nodes start in topological order, up to the frame's concurrency.
    /// Approvals, loops, sub-workflows, waits and variable writes are
    /// *exclusive*: they start only when nothing else in the frame runs, so
    /// pauses and shared state stay well defined. With concurrency 1 this is
    /// exactly the sequential order of earlier releases.
    ///
    /// With concurrency above 1, a node's expressions see the outputs of its
    /// upstream nodes only (not of unrelated branches that may or may not
    /// have finished), so results do not depend on timing. An unhandled
    /// failure stops the frame: running siblings are aborted and recorded as
    /// `cancelled`, then the run fails.
    fn run_frame<'a>(
        &'a self,
        r: &'a mut Value,
        f: &'a Frame<'a>,
        token: &'a mut Option<String>,
    ) -> Boxed<'a, bool> {
        Box::pin(async move {
            use futures_util::stream::{FuturesUnordered, StreamExt};
            let parallel = f.concurrency > 1;
            let ancestors = if parallel {
                frame_ancestors(f)
            } else {
                BTreeMap::new()
            };
            let (report, mut attempts) = tokio::sync::mpsc::unbounded_channel::<(String, u32)>();
            let mut inflight: FuturesUnordered<InFlight<'a>> = FuturesUnordered::new();
            let mut running: BTreeSet<String> = BTreeSet::new();
            loop {
                // Start every ready node we may start now.
                let mut progressed = true;
                while progressed {
                    progressed = false;
                    for nid in &f.order {
                        if running.contains(nid) {
                            continue;
                        }
                        let rec_ptr = node_ptr(&f.path, nid);
                        if settled(at(r, &rec_ptr)) {
                            continue;
                        }
                        let incoming: Vec<&Edge> = f
                            .workflow
                            .connections
                            .iter()
                            .filter(|e| &e.to == nid)
                            .collect();
                        let ready = incoming.iter().all(|e| {
                            let entry = f
                                .entry
                                .as_ref()
                                .is_some_and(|(l, _)| &e.from == l && e.port == "body");
                            entry || settled(at(r, &node_ptr(&f.path, &e.from)))
                        });
                        if !ready {
                            if parallel {
                                continue;
                            }
                            // Sequential frames follow topological order.
                            break;
                        }
                        let descriptor = self.pinned(r, f, nid)?;
                        let mut live: Vec<(String, Value)> = vec![];
                        for e in &incoming {
                            if let Some((loop_id, item)) = &f.entry {
                                if &e.from == loop_id && e.port == "body" {
                                    live.push((loop_id.clone(), item.clone()));
                                    continue;
                                }
                            }
                            let parent = at(r, &node_ptr(&f.path, &e.from));
                            if let Some(v) =
                                route(&e.from, parent, self.pinned(r, f, &e.from)?, &e.port)
                            {
                                live.push((e.from.clone(), v));
                            }
                        }
                        if !incoming.is_empty() && live.is_empty() {
                            *at_mut(r, &rec_ptr) = json!({"status":"skipped"});
                            self.persist(
                                r,
                                &f.limits,
                                &[
                                    Change::Node(&rec_ptr),
                                    Change::Event(
                                        "node.skipped",
                                        Some(nid),
                                        json!({"path": rec_ptr}),
                                    ),
                                ],
                            )?;
                            progressed = true;
                            continue;
                        }
                        let exclusive = descriptor.pauses_for_approval
                            || !matches!(descriptor.flow, Kind::Plain | Kind::Routing);
                        if exclusive && !running.is_empty() {
                            if parallel {
                                continue;
                            }
                            break;
                        }
                        if !exclusive && running.len() >= f.concurrency {
                            break;
                        }
                        if descriptor.pauses_for_approval
                            && !r["approvals"].as_array().into_iter().flatten().any(|a| {
                                a["node"] == json!(nid)
                                    && a["scope"].as_str().unwrap_or("") == f.scope
                            })
                        {
                            r["status"] = json!("waiting_approval");
                            r["waitingNode"] = json!(nid);
                            if !f.scope.is_empty() {
                                r["waitingScope"] = json!(f.scope);
                            }
                            return Ok(false);
                        }
                        let data = match live.len() {
                            _ if incoming.is_empty() => f.input.clone(),
                            1 => live[0].1.clone(),
                            _ => json!(live.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>()),
                        };
                        let env = self.environment(r, f, &data, ancestors.get(nid));
                        budget::charge(r, "nodeExecutions", 1, f.limits.node_executions)?;
                        let n = f.workflow.nodes.iter().find(|n| &n.id == nid).unwrap();
                        if exclusive {
                            let started = std::time::Instant::now();
                            let result = match descriptor.flow {
                                Kind::Loop => self.run_loop(r, f, n, &rec_ptr, &env, token).await,
                                Kind::Subworkflow => {
                                    self.run_subworkflow(r, f, n, &rec_ptr, &data, &env, token)
                                        .await
                                }
                                Kind::Wait => {
                                    self.enter_wait(r, f, n, &rec_ptr, &data, &env, token)
                                }
                                Kind::SetVariable => self.set_variable(r, f, n, &env),
                                Kind::Plain | Kind::Routing => {
                                    // An approved node runs like any other.
                                    *at_mut(r, &rec_ptr) = json!({"status":"running","attempts":1});
                                    self.persist(
                                        r,
                                        &f.limits,
                                        &[
                                            Change::Node(&rec_ptr),
                                            Change::Event(
                                                "node.started",
                                                Some(nid),
                                                json!({"path": rec_ptr, "attempt": 1}),
                                            ),
                                        ],
                                    )?;
                                    let mut sink = Some((nid.clone(), report.clone()));
                                    let result = self
                                        .call_node(f, n, descriptor, &data, &env, &live, &mut sink)
                                        .await
                                        .map(Step::Output);
                                    self.apply_attempts(r, f, &mut attempts)?;
                                    result
                                }
                            };
                            match result {
                                Ok(Step::Paused) => return Ok(false),
                                Ok(Step::Output(v)) => self.succeed(
                                    r,
                                    f,
                                    nid,
                                    descriptor,
                                    v,
                                    started.elapsed().as_millis(),
                                )?,
                                Err(e) => self.fail(r, f, nid, e, started.elapsed().as_millis())?,
                            }
                            progressed = true;
                            continue;
                        }
                        // A plain node: run it alongside others.
                        *at_mut(r, &rec_ptr) = json!({"status":"running","attempts":1});
                        self.persist(
                            r,
                            &f.limits,
                            &[
                                Change::Node(&rec_ptr),
                                Change::Event(
                                    "node.started",
                                    Some(nid),
                                    json!({"path": rec_ptr, "attempt": 1}),
                                ),
                            ],
                        )?;
                        running.insert(nid.clone());
                        let id = nid.clone();
                        let report = report.clone();
                        inflight.push(Box::pin(async move {
                            let started = std::time::Instant::now();
                            let mut sink = Some((id.clone(), report));
                            let result = self
                                .call_node(f, n, descriptor, &data, &env, &live, &mut sink)
                                .await;
                            (id, result, started.elapsed().as_millis())
                        }));
                        progressed = true;
                    }
                }
                if inflight.is_empty() {
                    break;
                }
                tokio::select! {
                    biased;
                    Some((id, attempt)) = attempts.recv() => {
                        self.record_attempt(r, f, &id, attempt)?;
                    }
                    Some((id, result, millis)) = inflight.next() => {
                        running.remove(&id);
                        // Attempts reported before the outcome are recorded first.
                        self.apply_attempts(r, f, &mut attempts)?;
                        let descriptor = self.pinned(r, f, &id)?;
                        let outcome = match result {
                            Ok(v) => self.succeed(r, f, &id, descriptor, v, millis),
                            Err(e) => self.fail(r, f, &id, e, millis),
                        };
                        if let Err(e) = outcome {
                            // Stop the frame: abort running siblings.
                            drop(inflight);
                            for other in &running {
                                let rec = at_mut(r, &node_ptr(&f.path, other));
                                rec["status"] = json!("cancelled");
                                rec["error"] = json!(format!("Stopped because node {id} failed"));
                            }
                            return Err(e);
                        }
                    }
                }
            }
            // Every node settled, or a sequential frame stopped at a node that
            // could not become ready (it never can: parents come first).
            Ok(f.order
                .iter()
                .all(|n| settled(at(r, &node_ptr(&f.path, n)))))
        })
    }

    /// Record a retry attempt that has started.
    fn record_attempt(&self, r: &mut Value, f: &Frame<'_>, id: &str, attempt: u32) -> Result<()> {
        let rec_ptr = node_ptr(&f.path, id);
        *at_mut(r, &rec_ptr) = json!({"status":"running","attempts":attempt});
        budget::charge(r, "nodeExecutions", 1, f.limits.node_executions)?;
        self.persist(
            r,
            &f.limits,
            &[
                Change::Node(&rec_ptr),
                Change::Event(
                    "node.started",
                    Some(id),
                    json!({"path": rec_ptr, "attempt": attempt}),
                ),
            ],
        )
    }

    /// Record every attempt report already queued.
    fn apply_attempts(
        &self,
        r: &mut Value,
        f: &Frame<'_>,
        attempts: &mut tokio::sync::mpsc::UnboundedReceiver<(String, u32)>,
    ) -> Result<()> {
        while let Ok((id, attempt)) = attempts.try_recv() {
            self.record_attempt(r, f, &id, attempt)?;
        }
        Ok(())
    }

    /// The pinned descriptor of a node of this frame.
    fn pinned(&self, r: &Value, f: &Frame<'_>, id: &str) -> Result<&'static NodeDescriptor> {
        let kind = f
            .workflow
            .nodes
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.kind.as_str());
        // Runs created before the registry have no pins: version 1.
        registry::resolve(
            at(r, &format!("{}/{}", f.pins, segment(id)))
                .as_str()
                .or(kind)
                .unwrap_or_default(),
        )
    }

    /// Record a node's success.
    fn succeed(
        &self,
        r: &mut Value,
        f: &Frame<'_>,
        nid: &str,
        descriptor: &NodeDescriptor,
        v: Value,
        millis: u128,
    ) -> Result<()> {
        let rec_ptr = node_ptr(&f.path, nid);
        let size = v.to_string().len() as u64;
        if let Err(e) = budget::charge(r, "outputBytes", size, f.limits.output_bytes) {
            return self.fail(r, f, nid, e, millis);
        }
        let rec = at_mut(r, &rec_ptr);
        if !rec.is_object() {
            *rec = json!({});
        }
        rec["status"] = json!("succeeded");
        rec["output"] = v;
        for key in ["error", "retryable", "handled"] {
            rec.as_object_mut().unwrap().remove(key);
        }
        let vars = format!("{}/vars", f.vars);
        let iterations = format!("{rec_ptr}/iterations/");
        let mut changes = vec![
            Change::Node(&rec_ptr),
            Change::Event(
                "node.succeeded",
                Some(nid),
                json!({"path": rec_ptr, "durationMs": millis as u64, "outputBytes": size}),
            ),
        ];
        if descriptor.flow == Kind::SetVariable {
            changes.push(Change::Vars(&vars));
        }
        if descriptor.flow == Kind::Loop {
            changes.push(Change::Clear(iterations));
        }
        self.persist(r, &f.limits, &changes)
    }

    /// Record a node's failure: handled (an `error` connection exists and the
    /// error is not a budget stop) continues the frame, otherwise `Err`.
    fn fail(
        &self,
        r: &mut Value,
        f: &Frame<'_>,
        nid: &str,
        e: anyhow::Error,
        millis: u128,
    ) -> Result<()> {
        let rec_ptr = node_ptr(&f.path, nid);
        let over = budget::find(&e);
        let handled = over.as_ref().is_none_or(|b| b.local)
            && f.workflow
                .connections
                .iter()
                .any(|c| c.from == nid && c.port == "error");
        let retryable = registry::is_retryable(&e);
        let rec = at_mut(r, &rec_ptr);
        if !rec.is_object() {
            *rec = json!({});
        }
        rec["status"] = json!("failed");
        rec["error"] = json!(crate::logging::redact(&e.to_string()));
        rec["retryable"] = json!(retryable);
        if let Some(b) = &over {
            rec["errorCode"] = json!("budget_exceeded");
            rec["budget"] = b.to_json();
        }
        if handled {
            rec["handled"] = json!(true);
            self.persist(
                r,
                &f.limits,
                &[
                    Change::Node(&rec_ptr),
                    Change::Event(
                        "node.failed",
                        Some(nid),
                        json!({"path": rec_ptr, "handled": true, "retryable": retryable, "durationMs": millis as u64}),
                    ),
                ],
            )?;
            return Ok(());
        }
        // Unhandled: the run stops, but the failure and its timing are still
        // recorded as a node event. A budget failure is not checkpointed again
        // (the checkpoint budget may be what ran out); finish_run writes it.
        if over.is_none() {
            self.persist(
                r,
                &f.limits,
                &[
                    Change::Node(&rec_ptr),
                    Change::Event(
                        "node.failed",
                        Some(nid),
                        json!({"path": rec_ptr, "handled": false, "retryable": retryable, "durationMs": millis as u64}),
                    ),
                ],
            )?;
        }
        Err(e)
    }

    fn environment(
        &self,
        r: &Value,
        f: &Frame<'_>,
        data: &Value,
        upstream: Option<&BTreeSet<String>>,
    ) -> Value {
        let mut nodes = f.outer.clone();
        if let Some(own) = at(r, &format!("{}/nodes", f.path)).as_object() {
            for (k, v) in own {
                if upstream.is_none_or(|u| u.contains(k)) {
                    nodes.insert(k.clone(), v["output"].clone());
                }
            }
        }
        let mut env = json!({"input": data, "nodes": nodes, "variables": f.workflow.variables});
        let vars = at(r, &format!("{}/vars", f.vars));
        if f.options.language >= 2 || vars.is_object() {
            env["vars"] = if vars.is_object() {
                vars.clone()
            } else {
                json!({})
            };
        }
        if f.options.language >= 2 {
            env["run"] = json!({"id": r["id"], "workflow": f.workflow.id});
        }
        for (k, v) in &f.extra {
            env[k] = v.clone();
        }
        env
    }

    /// Call a node's handler with retries, the node timeout, the output cap
    /// and the process-wide concurrency limit. Retry attempts after the first
    /// are reported on `report` (the frame records them).
    #[allow(clippy::too_many_arguments)]
    async fn call_node(
        &self,
        f: &Frame<'_>,
        n: &Node,
        d: &NodeDescriptor,
        data: &Value,
        env: &Value,
        live: &[(String, Value)],
        report: &mut Option<(String, tokio::sync::mpsc::UnboundedSender<(String, u32)>)>,
    ) -> Result<Value> {
        for attempt in 1..=n.retry.attempts {
            if attempt > 1 {
                if let Some((id, tx)) = report.as_ref() {
                    let _ = tx.send((id.clone(), attempt));
                }
            }
            let result = {
                let _slot = self
                    .slots
                    .acquire()
                    .await
                    .map_err(|_| anyhow!("Engine is shutting down"))?;
                let call = d.handler.execute(registry::NodeContext {
                    engine: self,
                    workflow: f.workflow,
                    node: n,
                    data,
                    env,
                    options: &f.options,
                    inputs: live,
                });
                match n.timeout {
                    Some(s) => match tokio::time::timeout(Duration::from_secs_f64(s), call).await {
                        Ok(result) => result,
                        Err(_) => Err(anyhow!("Node timed out after {s} s")),
                    },
                    None => call.await,
                }
            };
            let error = match result {
                Ok(v) if v.to_string().len() > 4 * 1024 * 1024 => {
                    permanent("Node output exceeds 4 MiB")
                }
                Ok(v) => return Ok(v),
                Err(e) => e,
            };
            if attempt == n.retry.attempts || !registry::is_retryable(&error) {
                return Err(error);
            }
            tokio::time::sleep(Duration::from_secs_f64(
                (n.retry.backoff * 2f64.powi(attempt as i32 - 1)).min(60.0),
            ))
            .await;
        }
        unreachable!("validated retry attempts are at least 1")
    }

    async fn run_loop(
        &self,
        r: &mut Value,
        f: &Frame<'_>,
        n: &Node,
        rec_ptr: &str,
        env: &Value,
        token: &mut Option<String>,
    ) -> Result<Step> {
        let p = expr::resolve(&n.parameters, env, &f.options).map_err(registry::make_permanent)?;
        let items = p["items"]
            .as_array()
            .ok_or_else(|| permanent("Loop requires an items array"))?
            .clone();
        let limit = p["maxIterations"]
            .as_u64()
            .unwrap_or(1000)
            .min(MAX_ITERATIONS);
        if items.len() as u64 > limit {
            return Err(budget::exceeded_locally(
                "loopIterations",
                limit,
                items.len() as u64,
                format!(
                    "Loop has {} items, more than its iteration limit of {limit}",
                    items.len()
                ),
            ));
        }
        let fresh = !at(r, rec_ptr)["iterations"].is_array();
        {
            let rec = at_mut(r, rec_ptr);
            // Keep finished iterations when continuing (approval, wait, resume).
            if fresh {
                *rec = json!({"status":"running","iterations":[],"count":items.len()});
            } else {
                rec["status"] = json!("running");
            }
        }
        let mut changes = vec![Change::Node(rec_ptr)];
        if fresh {
            changes.insert(0, Change::Clear(format!("{rec_ptr}/")));
        }
        self.checkpoint_changes(r, &changes)?;
        let order = frame_order(&f.order_all(), &f.owners, Some(&n.id));
        let frame_ptr = format!("{rec_ptr}/frame");
        loop {
            let index = at(r, rec_ptr)["iterations"].as_array().map_or(0, Vec::len);
            if index >= items.len() {
                break;
            }
            if at(r, &frame_ptr)["index"] != json!(index) {
                *at_mut(r, &frame_ptr) = json!({"index": index, "nodes": {}});
                self.checkpoint_changes(
                    r,
                    &[
                        Change::Clear(format!("{frame_ptr}/")),
                        Change::Node(rec_ptr),
                    ],
                )?;
            }
            let item = items[index].clone();
            let mut outer = f.outer.clone();
            if let Some(own) = at(r, &format!("{}/nodes", f.path)).as_object() {
                for (k, v) in own {
                    outer.insert(k.clone(), v["output"].clone());
                }
            }
            let mut extra = f.extra.clone();
            extra.insert("item".into(), item.clone());
            extra.insert("index".into(), json!(index));
            extra.insert(
                "loop".into(),
                json!({"id": n.id, "index": index, "count": items.len()}),
            );
            let body = Frame {
                workflow: f.workflow,
                owners: f.owners.clone(),
                order: order.clone(),
                path: frame_ptr.clone(),
                vars: f.vars.clone(),
                pins: f.pins.clone(),
                input: item.clone(),
                extra,
                outer,
                scope: format!("{}{}[{index}]/", f.scope, n.id),
                entry: Some((n.id.clone(), item)),
                options: f.options,
                chain: f.chain.clone(),
                concurrency: f.concurrency,
                limits: f.limits,
            };
            match self.run_frame(r, &body, token).await {
                Ok(true) => {
                    let result = frame_result(r, &frame_ptr, f.workflow, &order);
                    let rec = at_mut(r, rec_ptr);
                    // Results are kept in the run record: bound their total size.
                    let size =
                        rec["resultBytes"].as_u64().unwrap_or(0) + result.to_string().len() as u64;
                    if size > MAX_LOOP_RESULT_BYTES {
                        return Err(permanent(format!(
                            "Loop {} results exceed {} MiB at iteration {index}",
                            n.id,
                            MAX_LOOP_RESULT_BYTES / (1024 * 1024)
                        )));
                    }
                    rec["resultBytes"] = json!(size);
                    rec["iterations"].as_array_mut().unwrap().push(result);
                    rec.as_object_mut().unwrap().remove("frame");
                    self.checkpoint_changes(
                        r,
                        &[
                            Change::Iteration(rec_ptr, index),
                            Change::Clear(format!("{frame_ptr}/")),
                            Change::Node(rec_ptr),
                            Change::Event(
                                "loop.iteration",
                                Some(&n.id),
                                json!({"path": rec_ptr, "index": index}),
                            ),
                        ],
                    )?;
                }
                Ok(false) => return Ok(Step::Paused),
                Err(e) => return Err(e.context(format!("Loop {} iteration {index} failed", n.id))),
            }
        }
        let rec = at_mut(r, rec_ptr);
        let iterations = rec["iterations"].take();
        rec.as_object_mut().unwrap().remove("iterations");
        rec.as_object_mut().unwrap().remove("resultBytes");
        Ok(Step::Output(iterations))
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_subworkflow(
        &self,
        r: &mut Value,
        f: &Frame<'_>,
        n: &Node,
        rec_ptr: &str,
        data: &Value,
        env: &Value,
        token: &mut Option<String>,
    ) -> Result<Step> {
        let p = expr::resolve(&n.parameters, env, &f.options).map_err(registry::make_permanent)?;
        let id = p["workflow"]
            .as_str()
            .ok_or_else(|| permanent("Sub-workflow needs a workflow id"))?
            .to_owned();
        let mut chain = f.chain.clone();
        chain.push(f.workflow.id.clone());
        if chain.contains(&id) {
            return Err(permanent(format!(
                "Sub-workflow recursion: {} -> {id}",
                chain.join(" -> ")
            )));
        }
        if chain.len() > MAX_SUBWORKFLOW_DEPTH {
            return Err(budget::exceeded_locally(
                "subworkflowDepth",
                MAX_SUBWORKFLOW_DEPTH as u64,
                chain.len() as u64,
                format!("Sub-workflows nest at most {MAX_SUBWORKFLOW_DEPTH} levels"),
            ));
        }
        // The version is pinned in the record the first time the node runs.
        let pinned = at(r, rec_ptr)["version"].as_i64();
        let version = match pinned.or_else(|| p["version"].as_i64()) {
            Some(v) => v,
            None => self
                .db
                .lock()
                .unwrap()
                .query_row(
                    "SELECT MAX(version) FROM versions WHERE id=?",
                    [&id],
                    |row| row.get::<_, Option<i64>>(0),
                )?
                .ok_or_else(|| permanent(format!("Sub-workflow {id} not found")))?,
        };
        let body: String = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT body FROM versions WHERE id=? AND version=?",
                params![id, version],
                |row| row.get(0),
            )
            .map_err(|_| permanent(format!("Sub-workflow {id} version {version} not found")))?;
        let child: Workflow = serde_json::from_str(&body)?;
        let child = self
            .expand_plugins(&child)
            .map_err(registry::make_permanent)?;
        let child_order = validate(&child).map_err(registry::make_permanent)?;
        trust::ensure_usable(&self.db.lock().unwrap(), &child).map_err(registry::make_permanent)?;
        let language = workflow_language(&child);
        if language > expr::LATEST {
            return Err(permanent(format!(
                "Sub-workflow {id} uses expression language {language}, newer than this nodin supports"
            )));
        }
        let fresh = pinned.is_none() || !at(r, rec_ptr)["child"].is_object();
        {
            let rec = at_mut(r, rec_ptr);
            if fresh {
                *rec = json!({
                    "status": "running", "workflow": id, "version": version,
                    "child": {"nodes": {}, "nodeTypes": registry::pin(&child)?, "expressionLanguage": language}
                });
            } else {
                rec["status"] = json!("running");
            }
        }
        let mut changes = vec![Change::Node(rec_ptr)];
        if fresh {
            changes.insert(0, Change::Clear(format!("{rec_ptr}/child/")));
        }
        self.checkpoint_changes(r, &changes)?;
        let owners = loop_owners(&child)?;
        let child_ptr = format!("{rec_ptr}/child");
        let frame = Frame {
            workflow: &child,
            order: frame_order(&child_order, &owners, None),
            owners,
            path: child_ptr.clone(),
            vars: child_ptr.clone(),
            pins: format!("{child_ptr}/nodeTypes"),
            input: if p.get("input").is_some() {
                p["input"].clone()
            } else {
                data.clone()
            },
            extra: Map::new(),
            outer: Map::new(),
            scope: format!("{}{}/", f.scope, n.id),
            entry: None,
            options: options_for(&child, language),
            chain,
            concurrency: budget::concurrency(&child),
            limits: f.limits,
        };
        match self.run_frame(r, &frame, token).await {
            Ok(true) => {
                let order = frame.order.clone();
                Ok(Step::Output(frame_result(r, &child_ptr, &child, &order)))
            }
            Ok(false) => Ok(Step::Paused),
            Err(e) => Err(e.context(format!("Sub-workflow {id} version {version} failed"))),
        }
    }

    fn set_variable(&self, r: &mut Value, f: &Frame<'_>, n: &Node, env: &Value) -> Result<Step> {
        let p = expr::resolve(&n.parameters, env, &f.options).map_err(registry::make_permanent)?;
        let name = p["name"].as_str().unwrap_or_default();
        let valid = name.len() <= 64
            && name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid {
            return Err(permanent(
                "A variable name starts with a letter or _ and has at most 64 letters, digits or _",
            ));
        }
        let value = p["value"].clone();
        let vars = at_mut(r, &format!("{}/vars", f.vars));
        if !vars.is_object() {
            *vars = json!({});
        }
        if vars.as_object().unwrap().len() >= 256 && vars.get(name).is_none() {
            return Err(permanent("A run holds at most 256 variables"));
        }
        vars[name] = value.clone();
        Ok(Step::Output(value))
    }

    #[allow(clippy::too_many_arguments)]
    fn enter_wait(
        &self,
        r: &mut Value,
        f: &Frame<'_>,
        n: &Node,
        rec_ptr: &str,
        data: &Value,
        env: &Value,
        token: &mut Option<String>,
    ) -> Result<Step> {
        // Still waiting (continued without being resumed): pause again.
        if at(r, rec_ptr)["status"] == "waiting" && r["wait"]["path"] == json!(rec_ptr) {
            let mode = r["wait"]["mode"].as_str().unwrap_or("time");
            r["status"] = json!(if mode == "event" {
                "waiting_event"
            } else {
                "waiting_timer"
            });
            return Ok(Step::Paused);
        }
        let p = expr::resolve(&n.parameters, env, &f.options).map_err(registry::make_permanent)?;
        let mode = p["mode"].as_str().unwrap_or("time");
        let id = uuid::Uuid::new_v4().to_string();
        let mut secret = zeroize::Zeroizing::new([0u8; 32]);
        getrandom::fill(secret.as_mut()).map_err(|e| anyhow!("No secure random source: {e}"))?;
        let plain = hex::encode(secret.as_ref());
        let hash = hex::encode(sha2::Sha256::digest(plain.as_bytes()));
        let mut wait = json!({
            "id": id, "mode": mode, "node": n.id, "path": rec_ptr, "scope": f.scope,
            "created": now(), "tokenHash": hash, "input": data,
        });
        match mode {
            "time" => {
                let due = match (p["until"].as_f64(), p["seconds"].as_f64()) {
                    (Some(until), _) => until,
                    (None, Some(s)) if s.is_finite() && (0.0..=MAX_WAIT_SECONDS).contains(&s) => {
                        now() + s
                    }
                    _ => {
                        return Err(permanent(
                            "A time wait needs seconds (0 to one year) or until",
                        ))
                    }
                };
                if !due.is_finite() || due > now() + MAX_WAIT_SECONDS {
                    return Err(permanent("A wait can last at most one year"));
                }
                wait["dueAt"] = json!(due);
            }
            "event" => {
                let event = p["event"]
                    .as_str()
                    .filter(|e| !e.is_empty() && e.len() <= 120)
                    .ok_or_else(|| {
                        permanent("An event wait needs an event name (1–120 characters)")
                    })?;
                wait["event"] = json!(event);
            }
            other => return Err(permanent(format!("Unknown wait mode {other}"))),
        }
        let mut public = json!({"id": id, "mode": mode});
        for key in ["dueAt", "event"] {
            if let Some(v) = wait.get(key) {
                public[key] = v.clone();
            }
        }
        *at_mut(r, rec_ptr) = json!({"status": "waiting", "wait": public});
        r["status"] = json!(if mode == "event" {
            "waiting_event"
        } else {
            "waiting_timer"
        });
        r["wait"] = wait;
        *token = Some(plain);
        Ok(Step::Paused)
    }

    /// Continue a run paused on `flow.wait` (ADR-010). Timer waits resume only
    /// once due unless `early` is set; there is no timer service before H1.
    /// The payload becomes the wait node's output (default: its input for a
    /// timer, `null` for an event).
    pub async fn resume_wait(
        &self,
        id: &str,
        wait_id: &str,
        payload: Option<Value>,
        early: bool,
    ) -> Result<Value> {
        let _lock = self.lock_run(id)?;
        self.resume_wait_claimed(id, wait_id, payload, early, None)
            .await
    }

    /// [`Engine::resume_wait`] with the run lock held; `job` is the
    /// service's claimed job when a wakeup resumes the wait.
    pub(crate) async fn resume_wait_claimed(
        &self,
        id: &str,
        wait_id: &str,
        payload: Option<Value>,
        early: bool,
        job: Option<String>,
    ) -> Result<Value> {
        let mut r = self.run_record(id)?;
        let prior = r["status"].as_str().unwrap_or_default().to_owned();
        if !WAIT_STATUSES.contains(&prior.as_str()) {
            bail!("This execution is not waiting on a wait node")
        }
        let wait = r["wait"].clone();
        if wait["id"] != json!(wait_id) {
            bail!("This execution is not waiting on wait {wait_id}")
        }
        if wait["mode"] == "time" && !early && wait["dueAt"].as_f64().is_some_and(|d| d > now()) {
            bail!(
                "This wait is not due until {} (Unix time); resume it early explicitly to continue now",
                wait["dueAt"]
            )
        }
        let w: Workflow = serde_json::from_value(r["workflow"].clone())
            .context("Execution has no resumable snapshot")?;
        validate(&w)?;
        trust::ensure_usable(&self.db.lock().unwrap(), &w)?;
        registry::check_pins(&r)?;
        let output = payload.unwrap_or_else(|| {
            if wait["mode"] == "time" {
                wait["input"].clone()
            } else {
                Value::Null
            }
        });
        if output.to_string().len() > 1024 * 1024 {
            bail!("Wait payload exceeds 1 MiB")
        }
        let path = wait["path"]
            .as_str()
            .context("Invalid wait state")?
            .to_owned();
        *at_mut(&mut r, &path) = json!({
            "status": "succeeded", "output": output,
            "wait": {"id": wait["id"], "mode": wait["mode"], "resumed": now(), "early": early},
        });
        if !r["waits"].is_array() {
            r["waits"] = json!([]);
        }
        r["waits"].as_array_mut().unwrap().push(json!({
            "id": wait["id"], "node": wait["node"], "mode": wait["mode"], "resumed": now(), "early": early,
        }));
        r.as_object_mut().unwrap().remove("wait");
        r.as_object_mut().unwrap().remove("finished");
        r["status"] = json!("running");
        let automatic = job.is_some();
        let job = self.claim_run(&r, &prior, "resume_wait", job, |tx| {
            // The wakeup (if any) is consumed in the same transaction.
            tx.execute(
                "UPDATE wakeups SET state='consumed', detail=? WHERE run_id=? AND wait_id=? AND state IN('pending','fired')",
                params![
                    if automatic { "resumed by the timer service" } else if early { "resumed early by hand" } else { "resumed by hand" },
                    id,
                    wait_id
                ],
            )?;
            Self::append_event(
                tx,
                id,
                "wait.resumed",
                wait["node"].as_str(),
                &json!({"wait": wait_id, "early": early, "byTimer": automatic}),
            )
        })?;
        let input = r["input"].clone();
        self.under_lease(job, id.to_owned(), self.execute_run(w, input, r))
            .await
    }

    /// Resume an event wait by the token returned when the wait started.
    /// The token is never stored, only its SHA-256.
    pub async fn resume_wait_token(&self, token: &str, payload: Option<Value>) -> Result<Value> {
        let hash = hex::encode(sha2::Sha256::digest(token.trim().as_bytes()));
        let found = {
            let db = self.db.lock().unwrap();
            // The wait lives in the head (format 2) or the whole body (format 1).
            let mut s = db.prepare("SELECT id, body FROM runs WHERE status='waiting_event'")?;
            let rows = s.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut found = None;
            for row in rows {
                let (id, body) = row?;
                let r: Value = serde_json::from_str(&body)?;
                if r["wait"]["tokenHash"] == json!(hash) {
                    found = Some((id, r["wait"]["id"].as_str().unwrap_or_default().to_owned()));
                    break;
                }
            }
            found
        };
        let (id, wait_id) = found.context("No execution is waiting for this token")?;
        self.resume_wait(&id, &wait_id, payload, false).await
    }
}

impl Frame<'_> {
    /// The full topological order of the frame's workflow.
    fn order_all(&self) -> Vec<String> {
        validate(self.workflow).unwrap_or_default()
    }
}
