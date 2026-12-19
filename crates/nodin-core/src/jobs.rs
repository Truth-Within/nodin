//! Jobs, atomic claims, leases and heartbeats (ADR-004; Milestone H1).
//!
//! Every execution — a new run, a resumed wait, an approval, a reviewed or
//! automatic recovery — runs as a **job**. Executing requires both:
//!
//! - the job's database lease (`jobs.owner`, `jobs.lease_expires_at`), renewed
//!   every third of the lease by a heartbeat that compares the owner; and
//! - the run's OS file lock (`run-locks/<uuid>.lock`), which proves a live
//!   process on this machine.
//!
//! Every checkpoint re-checks the lease inside its transaction, so a worker
//! whose lease was lost (or taken over) cannot commit another node result.
//!
//! In-process execution (the CLI and desktop without the service) uses the
//! same protocol: the job is inserted already claimed by the caller, in the
//! same transaction that creates or claims the run. A service started later
//! therefore can never execute the same run twice.
//!
//! A job is **orphaned** when its lease has expired and its run's file lock
//! can be acquired. [`Engine::recover_orphans`] then requeues runs whose
//! in-flight nodes are all idempotent (bounded by [`MAX_AUTOMATIC_RECOVERIES`])
//! and marks the others `interrupted`, to wait for reviewed recovery.
use super::*;
use std::future::Future;

/// Default lease length.
pub const DEFAULT_LEASE_SECONDS: f64 = 30.0;
/// Automatic recoveries of one run before it waits for review.
pub const MAX_AUTOMATIC_RECOVERIES: usize = 3;

#[derive(Clone)]
pub(crate) struct Lease {
    job: String,
    run: String,
    owner: Arc<str>,
}

tokio::task_local! {
    static LEASE: Lease;
}

/// A claimed job.
#[derive(Clone, Debug)]
pub struct Claim {
    pub job: String,
    pub run: String,
    pub kind: String,
    pub payload: Value,
}

impl Engine {
    /// Inside a checkpoint transaction: refuse to commit when the current
    /// task executes `run` under a lease that is no longer held.
    pub(crate) fn check_lease(&self, tx: &Connection, run: &str) -> Result<()> {
        let Ok(lease) = LEASE.try_with(Lease::clone) else {
            return Ok(());
        };
        if lease.run != run {
            return Ok(());
        }
        let held: i64 = tx.query_row(
            "SELECT COUNT(*) FROM jobs WHERE id=? AND owner=? AND state='claimed' AND lease_expires_at>?",
            params![lease.job, &*lease.owner, now()],
            |r| r.get(0),
        )?;
        if held == 0 {
            bail!(registry::permanent(
                "Execution lease lost: another executor may own this run; stopping without committing further results"
            ))
        }
        Ok(())
    }

    /// Insert a job already claimed by this engine (in-process execution).
    pub(crate) fn claim_inline(&self, tx: &Connection, run: &str, kind: &str) -> Result<String> {
        let job = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO jobs(id,run_id,kind,state,available_at,owner,lease_expires_at,attempts,created)
             VALUES(?,?,?,'claimed',?,?,?,1,?)",
            params![
                job,
                run,
                kind,
                now(),
                &*self.owner,
                now() + self.lease_seconds,
                now()
            ],
        )?;
        Ok(job)
    }

    /// Run `work` as the holder of `job`, renewing its lease, then record
    /// the job's outcome.
    pub(crate) async fn under_lease<F>(&self, job: String, run: String, work: F) -> Result<Value>
    where
        F: Future<Output = Result<Value>>,
    {
        let lease = Lease {
            job: job.clone(),
            run: run.clone(),
            owner: self.owner.clone(),
        };
        // A dedicated thread, so heartbeats continue while the executor runs
        // synchronous work on a single-threaded runtime.
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let heartbeat = {
            let engine = self.clone();
            let job = job.clone();
            std::thread::spawn(move || {
                let period = Duration::from_secs_f64(engine.lease_seconds / 3.0);
                while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                    stopped.recv_timeout(period)
                {
                    let renewed = engine.db.lock().unwrap().execute(
                        "UPDATE jobs SET lease_expires_at=? WHERE id=? AND owner=? AND state='claimed'",
                        params![now() + engine.lease_seconds, job, &*engine.owner],
                    );
                    if !matches!(renewed, Ok(1)) {
                        // Lost: checkpoints now fail before committing.
                        return;
                    }
                }
            })
        };
        let outcome = LEASE.scope(lease, work).await;
        drop(stop);
        let _ = heartbeat.join();
        let (state, result) = match &outcome {
            Ok(r) => ("done", r["status"].as_str().unwrap_or("unknown").to_owned()),
            Err(e) => ("failed", e.to_string()),
        };
        self.db.lock().unwrap().execute(
            "UPDATE jobs SET state=?,finished=?,result=? WHERE id=? AND owner=? AND state='claimed'",
            params![state, now(), result, job, &*self.owner],
        )?;
        outcome
    }

    /// Queue a new run of a saved workflow for an executor (service or
    /// [`Engine::work_one`]). Returns the queued run record.
    pub fn enqueue(&self, workflow_id: &str, input: Value) -> Result<Value> {
        let w = self.expand_plugins(&self.workflow(workflow_id)?)?;
        validate(&w)?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let r = self.enqueue_tx(&tx, &w, workflow_id, input, None)?;
        tx.commit()?;
        Ok(r)
    }

    pub(crate) fn enqueue_tx(
        &self,
        tx: &Connection,
        w: &Workflow,
        workflow_id: &str,
        input: Value,
        trigger: Option<Value>,
    ) -> Result<Value> {
        let run_id = uuid::Uuid::new_v4().to_string();
        let mut r = json!({"id":run_id,"workflow_id":workflow_id,"created":now(),"status":"queued","nodes":{},"workflow":w,"nodeTypes":registry::pin(w)?,"expressionLanguage":executor::workflow_language(w),"input":input,"approvals":[]});
        if let Some(t) = trigger {
            r["trigger"] = t;
        }
        self.insert_run(tx, &r)?;
        tx.execute(
            "INSERT INTO jobs(id,run_id,kind,state,available_at,created) VALUES(?,?,'start','queued',?,?)",
            params![uuid::Uuid::new_v4().to_string(), run_id, now(), now()],
        )?;
        Self::append_event(tx, &run_id, "run.queued", None, &json!({}))?;
        Ok(r)
    }

    /// Atomically claim the next available job (one statement in an
    /// `IMMEDIATE` transaction; at most one executor can win a job).
    pub fn claim_next(&self) -> Result<Option<Claim>> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let claim = tx
            .query_row(
                "UPDATE jobs SET state='claimed', owner=?, lease_expires_at=?, attempts=attempts+1
                 WHERE id=(SELECT id FROM jobs WHERE state='queued' AND available_at<=?
                           ORDER BY priority, available_at LIMIT 1)
                 RETURNING id, run_id, kind, payload",
                params![&*self.owner, now() + self.lease_seconds, now()],
                |r| {
                    Ok(Claim {
                        job: r.get(0)?,
                        run: r.get(1)?,
                        kind: r.get(2)?,
                        payload: serde_json::from_str(&r.get::<_, String>(3)?)
                            .unwrap_or(Value::Null),
                    })
                },
            )
            .ok();
        tx.commit()?;
        Ok(claim)
    }

    /// Give a claimed job back (for example, its run is locked by a live
    /// client): it becomes available again after `delay` seconds.
    fn release(&self, job: &str, delay: f64, reason: &str) -> Result<()> {
        self.db.lock().unwrap().execute(
            "UPDATE jobs SET state='queued', owner=NULL, lease_expires_at=NULL, available_at=?, result=?
             WHERE id=? AND owner=? AND state='claimed'",
            params![now() + delay, reason, job, &*self.owner],
        )?;
        Ok(())
    }

    fn finish_job(&self, job: &str, state: &str, result: &str) -> Result<()> {
        self.db.lock().unwrap().execute(
            "UPDATE jobs SET state=?,finished=?,result=? WHERE id=? AND owner=? AND state='claimed'",
            params![state, now(), result, job, &*self.owner],
        )?;
        Ok(())
    }

    /// Claim and execute one job. `Ok(None)` when nothing is available.
    pub async fn work_one(&self) -> Result<Option<Value>> {
        let Some(claim) = self.claim_next()? else {
            return Ok(None);
        };
        Ok(Some(self.execute_claim(claim).await))
    }

    /// Execute a claimed job. Never fails: the outcome is returned as JSON
    /// and recorded on the job.
    pub async fn execute_claim(&self, claim: Claim) -> Value {
        tracing::debug!(target: "nodin::jobs", job = %claim.job, run = %claim.run, kind = %claim.kind, "job claimed");
        let lock = match self.lock_run(&claim.run) {
            Ok(lock) => lock,
            Err(_) => {
                // A live client holds the run: try again later.
                let _ = self.release(&claim.job, 1.0, "run locked by a live client");
                return json!({"job": claim.job, "run": claim.run, "outcome": "deferred"});
            }
        };
        let outcome = match claim.kind.as_str() {
            "start" => self.start_queued(&claim).await,
            "resume_wait" => self.resume_wait_job(&claim).await,
            "recover" => self.recover_job(&claim).await,
            other => Err(anyhow::anyhow!("Unknown job kind {other}")),
        };
        drop(lock);
        match outcome {
            Ok(v) => json!({"job": claim.job, "run": claim.run, "outcome": v}),
            Err(e) => {
                let _ = self.finish_job(&claim.job, "failed", &e.to_string());
                json!({"job": claim.job, "run": claim.run, "error": e.to_string()})
            }
        }
    }

    async fn start_queued(&self, claim: &Claim) -> Result<Value> {
        let mut r = self.run_record(&claim.run)?;
        if r["status"] != "queued" {
            self.finish_job(&claim.job, "done", "skipped: run is no longer queued")?;
            return Ok(json!("skipped"));
        }
        let w: Workflow =
            serde_json::from_value(r["workflow"].clone()).context("Queued run has no snapshot")?;
        r["status"] = json!("running");
        {
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let cancelled: i64 = tx.query_row(
                "SELECT COUNT(*) FROM cancellations WHERE id=?",
                [&claim.run],
                |row| row.get(0),
            )?;
            if cancelled > 0 {
                drop(tx);
                drop(db);
                self.finish_job(&claim.job, "done", "skipped: cancelled")?;
                return Ok(json!("cancelled"));
            }
            let changed = tx.execute(
                "UPDATE runs SET status='running' WHERE id=? AND status='queued'",
                [&claim.run],
            )?;
            if changed != 1 {
                drop(tx);
                drop(db);
                self.finish_job(&claim.job, "done", "skipped: claimed elsewhere")?;
                return Ok(json!("skipped"));
            }
            self.write_all(&tx, &r)?;
            Self::append_event(
                &tx,
                &claim.run,
                "run.started",
                None,
                &json!({"job": claim.job}),
            )?;
            tx.commit()?;
        }
        let input = r["input"].clone();
        let r = self
            .under_lease(
                claim.job.clone(),
                claim.run.clone(),
                self.execute_run(w, input, r),
            )
            .await?;
        Ok(r["status"].clone())
    }

    async fn resume_wait_job(&self, claim: &Claim) -> Result<Value> {
        let wait_id = claim.payload["waitId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let wakeup = claim.payload["wakeup"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let record = self.run_record(&claim.run)?;
        let waiting = executor::WAIT_STATUSES.contains(&record["status"].as_str().unwrap_or(""))
            && record["wait"]["id"] == json!(wait_id);
        if !waiting {
            // Cancelled, resumed by hand or replaced: a stale wakeup.
            self.db.lock().unwrap().execute(
                "UPDATE wakeups SET state='cancelled', detail='run no longer waits on this wait' WHERE id=? AND state='fired'",
                [&wakeup],
            )?;
            self.finish_job(&claim.job, "done", "skipped: wait no longer active")?;
            return Ok(json!("skipped"));
        }
        let due = record["wait"]["dueAt"].as_f64().unwrap_or(0.0);
        if due > now() {
            // The clock moved back after the wakeup fired: wait again.
            self.db.lock().unwrap().execute(
                "UPDATE wakeups SET state='pending', job_id=NULL, detail='clock moved back; rescheduled' WHERE id=? AND state='fired'",
                [&wakeup],
            )?;
            self.finish_job(&claim.job, "done", "rescheduled: not yet due")?;
            return Ok(json!("rescheduled"));
        }
        match self
            .resume_wait_claimed(&claim.run, &wait_id, None, false, Some(claim.job.clone()))
            .await
        {
            Ok(r) => Ok(r["status"].clone()),
            Err(e) => {
                let mut db = self.db.lock().unwrap();
                db.execute(
                    "UPDATE wakeups SET state='failed', detail=? WHERE id=? AND state IN('fired','consumed')",
                    params![e.to_string(), wakeup],
                )?;
                let tx = db.transaction()?;
                Self::append_event(
                    &tx,
                    &claim.run,
                    "wait.resume_failed",
                    record["wait"]["node"].as_str(),
                    &json!({"wait": wait_id, "error": e.to_string()}),
                )?;
                tx.commit()?;
                Err(e)
            }
        }
    }

    async fn recover_job(&self, claim: &Claim) -> Result<Value> {
        let r = self
            .resume_claimed(&claim.run, false, Some(claim.job.clone()), true)
            .await?;
        Ok(r["status"].clone())
    }

    /// Whether every node record still marked `running` (an operation that
    /// may have been in flight) is idempotent, so the run may continue
    /// without review.
    pub(crate) fn in_flight_idempotent(&self, r: &Value) -> bool {
        fn walk(engine: &Engine, nodes: &Value, w: Option<&Workflow>) -> bool {
            let Some(records) = nodes.as_object() else {
                return true;
            };
            records.iter().all(|(id, rec)| {
                let node = w.and_then(|w| w.nodes.iter().find(|n| &n.id == id));
                let container = rec.get("frame").is_some() || rec.get("child").is_some();
                if rec["status"] == "running" && !container {
                    let Some(node) = node else { return false };
                    if !registry::idempotent(node) {
                        return false;
                    }
                }
                let frame_ok = rec
                    .get("frame")
                    .and_then(|f| f.get("nodes"))
                    .is_none_or(|inner| walk(engine, inner, w));
                let child_ok = match rec.get("child").and_then(|c| c.get("nodes")) {
                    None => true,
                    Some(inner) => {
                        let child: Option<Workflow> = (|| {
                            let id = rec["workflow"].as_str()?;
                            let version = rec["version"].as_i64()?;
                            let body: String = engine
                                .db
                                .lock()
                                .unwrap()
                                .query_row(
                                    "SELECT body FROM versions WHERE id=? AND version=?",
                                    params![id, version],
                                    |r| r.get(0),
                                )
                                .ok()?;
                            let w: Workflow = serde_json::from_str(&body).ok()?;
                            engine.expand_plugins(&w).ok()
                        })();
                        child.is_some() && walk(engine, inner, child.as_ref())
                    }
                };
                frame_ok && child_ok
            })
        }
        let w: Option<Workflow> = serde_json::from_value(r["workflow"].clone()).ok();
        w.is_some() && walk(self, &r["nodes"], w.as_ref())
    }

    /// Find jobs whose lease expired and whose run is not locked by a live
    /// process, and recover them (ADR-004 crash recovery).
    pub fn recover_orphans(&self) -> Result<Vec<Value>> {
        let expired: Vec<(String, String, String, String)> = {
            let db = self.db.lock().unwrap();
            let mut s = db.prepare(
                "SELECT id, run_id, kind, payload FROM jobs WHERE state='claimed' AND lease_expires_at<?",
            )?;
            let rows = s.query_map([now()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut recovered = vec![];
        for (job, run, kind, payload) in expired {
            let Ok(_lock) = self.lock_run(&run) else {
                continue; // Still executing in a live process.
            };
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let taken = tx.execute(
                "UPDATE jobs SET state='failed', finished=?, result='orphaned: lease expired'
                 WHERE id=? AND state='claimed' AND lease_expires_at<?",
                params![now(), job, now()],
            )?;
            if taken != 1 {
                continue;
            }
            let mut r = self.load_run(&tx, &run)?;
            let status = r["status"].as_str().unwrap_or_default().to_owned();
            // The job never got past its precondition (the run is still
            // queued, or still waiting on the wait this job resumes): requeue
            // the same work. Otherwise decide from the run's state.
            let untouched = match kind.as_str() {
                "start" => status == "queued",
                "resume_wait" => {
                    executor::WAIT_STATUSES.contains(&status.as_str())
                        && serde_json::from_str::<Value>(&payload)
                            .ok()
                            .is_some_and(|p| p["waitId"] == r["wait"]["id"])
                }
                _ => false,
            };
            let decision = match status.as_str() {
                _ if untouched => {
                    tx.execute(
                        "INSERT INTO jobs(id,run_id,kind,payload,state,available_at,created) VALUES(?,?,?,?,'queued',?,?)",
                        params![uuid::Uuid::new_v4().to_string(), run, kind, payload, now(), now()],
                    )?;
                    "requeued"
                }
                "running" => {
                    let automatic = r["recoveries"].as_array().map_or(0, |a| {
                        a.iter().filter(|e| e["automatic"] == json!(true)).count()
                    });
                    let allowed = r["workflow"]["settings"]["autoRecover"] != json!(false);
                    if allowed
                        && automatic < MAX_AUTOMATIC_RECOVERIES
                        && self.in_flight_idempotent(&r)
                    {
                        tx.execute(
                            "INSERT INTO jobs(id,run_id,kind,state,available_at,created) VALUES(?,?,'recover','queued',?,?)",
                            params![uuid::Uuid::new_v4().to_string(), run, now(), now()],
                        )?;
                        "recovering"
                    } else {
                        r["status"] = json!("interrupted");
                        r["error"] = json!(
                            "The executor stopped unexpectedly. Review the run: an operation that was in flight may have had external effects"
                        );
                        self.write_all(&tx, &r)?;
                        "interrupted"
                    }
                }
                _ => "settled",
            };
            Self::append_event(
                &tx,
                &run,
                "run.orphaned",
                None,
                &json!({"job": job, "decision": decision}),
            )?;
            tx.commit()?;
            recovered.push(json!({"run": run, "job": job, "decision": decision}));
        }
        Ok(recovered)
    }
}

/// Host name for executor identities (no lookups, never fails).
pub(crate) fn host() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "local".into())
}
