//! The background service: wakeups (due waits, interval schedules), the job
//! worker pool, orphan recovery and graceful drain (ADR-004, ADR-010; H1).
//!
//! **Timers.** Every durable timer is a `wakeups` row with an absolute due
//! time (Unix seconds, wall clock). The service loop fires due rows in one
//! `IMMEDIATE` transaction that also queues the job doing the work, so a
//! wakeup fires at most once even with several services or a crash in
//! between: a crash before the commit leaves it pending; a crash after it
//! leaves a queued job, which survives the restart.
//!
//! **Waits never resume twice.** A wait is resumed only through
//! [`Engine::resume_wait`]'s compare-and-set on the run status and the wait
//! id; the wakeup, the job claim and the run lock are further guards. A
//! wakeup whose run no longer waits on that wait (cancelled, resumed by hand,
//! finished) is marked `cancelled` and does nothing.
//!
//! **Clock changes.** Due times are wall-clock instants. The loop re-reads the
//! clock on every tick (at most one second apart), so a clock change shifts
//! firing to the new wall time. If the clock moves back between firing and
//! execution, the job sees the wait is not due and puts the wakeup back to
//! pending; a wait is never resumed before its due time on the clock that
//! executes it. Interval schedules that were missed while the service was
//! stopped (or the clock jumped forward) fire once, not once per missed
//! interval.
//!
//! **Permissions.** Timer and schedule jobs execute exactly like a user's
//! own resume or run: snapshot validation, trust and revocation checks,
//! registry pins and per-node grants all apply.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::task::JoinSet;

/// Seconds a draining service waits for running jobs before stopping them.
pub const DRAIN_SECONDS: f64 = 30.0;
/// Concurrent jobs (runs) one service executes.
pub const SERVICE_WORKERS: usize = 4;

/// A due wakeup row: id, kind, run, wait, workflow, interval, due time.
type DueWakeup = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<f64>,
    f64,
);

impl Engine {
    /// Run a saved workflow every `interval` seconds while the service runs.
    pub fn schedule(&self, id: &str, interval: f64) -> Result<Value> {
        self.workflow(id)?;
        if !interval.is_finite() || !(1.0..=31536000.0).contains(&interval) {
            bail!("Invalid interval")
        }
        self.db.lock().unwrap().execute(
            "INSERT INTO wakeups(id,kind,workflow_id,interval,due_at,state,created)
             VALUES(?,'schedule',?,?,?,'pending',?)
             ON CONFLICT(workflow_id) WHERE kind='schedule'
             DO UPDATE SET interval=excluded.interval, due_at=excluded.due_at, state='pending'",
            params![
                format!("schedule:{id}"),
                id,
                interval,
                now() + interval,
                now()
            ],
        )?;
        Ok(json!({"id":id,"interval":interval}))
    }
    pub fn unschedule(&self, id: &str) -> Result<Value> {
        let removed = self.db.lock().unwrap().execute(
            "DELETE FROM wakeups WHERE kind='schedule' AND workflow_id=?",
            [id],
        )?;
        Ok(json!({"id":id,"removed":removed>0}))
    }
    /// Interval schedules.
    pub fn schedules(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut s = db.prepare(
            "SELECT workflow_id, interval, due_at FROM wakeups WHERE kind='schedule' ORDER BY workflow_id",
        )?;
        let rows = s.query_map([], |r| {
            Ok(json!({"id": r.get::<_, String>(0)?, "interval": r.get::<_, f64>(1)?, "next": r.get::<_, f64>(2)?}))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    /// Pending and recent wakeups (newest first), for status and tests.
    pub fn wakeups(&self, run: Option<&str>) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut s = db.prepare(
            "SELECT id,kind,run_id,wait_id,workflow_id,due_at,state,fired_at,job_id,detail FROM wakeups
             WHERE (? IS NULL OR run_id=?) ORDER BY created DESC LIMIT 200",
        )?;
        let rows = s.query_map(params![run, run], |r| {
            Ok(json!({
                "id": r.get::<_, String>(0)?, "kind": r.get::<_, String>(1)?,
                "run": r.get::<_, Option<String>>(2)?, "wait": r.get::<_, Option<String>>(3)?,
                "workflow": r.get::<_, Option<String>>(4)?, "dueAt": r.get::<_, f64>(5)?,
                "state": r.get::<_, String>(6)?, "firedAt": r.get::<_, Option<f64>>(7)?,
                "job": r.get::<_, Option<String>>(8)?, "detail": r.get::<_, Option<String>>(9)?,
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Fire every due wakeup: queue a resume job for each due timer wait and
    /// a new run for each due schedule. Returns how many fired.
    pub fn fire_due_wakeups(&self) -> Result<usize> {
        let due: Vec<DueWakeup> = {
            let db = self.db.lock().unwrap();
            let mut s = db.prepare(
                "SELECT id,kind,run_id,wait_id,workflow_id,interval,due_at FROM wakeups
                 WHERE state='pending' AND due_at<=? ORDER BY due_at LIMIT 100",
            )?;
            let rows = s.query_map([now()], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut fired = 0;
        for (id, kind, run, wait, workflow, interval, due_at) in due {
            // Schedules need the workflow loaded outside the transaction.
            let schedule = if kind == "schedule" {
                let wid = workflow.clone().unwrap_or_default();
                match self.workflow(&wid).and_then(|w| self.expand_plugins(&w)) {
                    Ok(w) => Some(Ok(w)),
                    Err(e) => Some(Err(e)),
                }
            } else {
                None
            };
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            match kind.as_str() {
                "wait" | "retry" => {
                    let job = uuid::Uuid::new_v4().to_string();
                    let changed = tx.execute(
                        "UPDATE wakeups SET state='fired', fired_at=?, job_id=? WHERE id=? AND state='pending' AND due_at<=?",
                        params![now(), job, id, now()],
                    )?;
                    if changed != 1 {
                        continue; // Another service fired it first.
                    }
                    let run = run.unwrap_or_default();
                    let (job_kind, payload) = if kind == "wait" {
                        ("resume_wait", json!({"waitId": wait, "wakeup": id}))
                    } else {
                        ("recover", json!({"wakeup": id}))
                    };
                    tx.execute(
                        "INSERT INTO jobs(id,run_id,kind,payload,state,available_at,created) VALUES(?,?,?,?,'queued',?,?)",
                        params![job, run, job_kind, payload.to_string(), now(), now()],
                    )?;
                    Self::append_event(
                        &tx,
                        &run,
                        "wait.due",
                        None,
                        &json!({"wait": wait, "wakeup": id, "dueAt": due_at, "lateBy": (now() - due_at).max(0.0)}),
                    )?;
                }
                "schedule" => {
                    let interval = interval.unwrap_or(60.0).max(1.0);
                    // Missed intervals fire once (no burst after downtime).
                    let next = (due_at + interval).max(now() + 1.0);
                    let changed = tx.execute(
                        "UPDATE wakeups SET due_at=?, fired_at=? WHERE id=? AND state='pending' AND due_at=?",
                        params![next, now(), id, due_at],
                    )?;
                    if changed != 1 {
                        continue;
                    }
                    let wid = workflow.unwrap_or_default();
                    match schedule.unwrap() {
                        Ok(w) if validate(&w).is_ok() => {
                            self.enqueue_tx(
                                &tx,
                                &w,
                                &wid,
                                json!({"scheduled": true}),
                                Some(json!({"kind": "schedule", "wakeup": id, "dueAt": due_at})),
                            )?;
                        }
                        Ok(_) | Err(_) => {
                            tx.execute(
                                "UPDATE wakeups SET detail='workflow missing or invalid; schedule skipped' WHERE id=?",
                                [&id],
                            )?;
                        }
                    }
                }
                _ => continue,
            }
            tx.commit()?;
            fired += 1;
        }
        Ok(fired)
    }

    pub fn stop_service(&self) -> Result<Value> {
        if self.lock_service().is_ok() {
            return Ok(json!({"status":"not_running"}));
        }
        self.db
            .lock()
            .unwrap()
            .execute("INSERT OR REPLACE INTO service_control VALUES(1,1)", [])?;
        Ok(json!({"status":"stop_requested","mode":"drain","drainSeconds":DRAIN_SECONDS}))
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
    /// Whether a background service currently holds the service lock.
    pub fn service_running(&self) -> bool {
        self.lock_service().is_err()
    }

    /// Run the background service until stopped (`n3n engine stop`, Ctrl-C):
    /// fires wakeups, recovers orphaned jobs and executes queued jobs with at
    /// most [`SERVICE_WORKERS`] at a time. Stopping drains: no new claims,
    /// running jobs get [`DRAIN_SECONDS`] to finish, then their leases are
    /// released so the next executor recovers them.
    pub async fn serve(&self) -> Result<()> {
        self.serve_with(SERVICE_WORKERS, Duration::from_secs_f64(DRAIN_SECONDS))
            .await
    }

    pub async fn serve_with(&self, workers: usize, drain: Duration) -> Result<()> {
        let _lock = self.lock_service()?;
        self.db
            .lock()
            .unwrap()
            .execute("DELETE FROM service_control", [])?;
        self.write_service_file()?;
        tracing::info!(target: "nodin::service", owner = %self.owner(), workers, "service started");
        let mut running: JoinSet<Value> = JoinSet::new();
        let interrupted = Arc::new(AtomicBool::new(false));
        {
            let flag = interrupted.clone();
            tokio::spawn(async move {
                if tokio::signal::ctrl_c().await.is_ok() {
                    flag.store(true, Ordering::SeqCst);
                }
            });
        }
        let mut last_recovery = 0.0;
        let mut last_sweep = 0.0;
        let result = loop {
            if interrupted.load(Ordering::SeqCst) || self.stopping()? {
                break Ok(());
            }
            while running.try_join_next().is_some() {}
            if now() - last_recovery >= (self.lease_seconds / 3.0).min(5.0) {
                if let Err(e) = self.recover_orphans() {
                    service_warning("Orphan recovery failed", &e);
                }
                last_recovery = now();
            }
            if now() - last_sweep >= 3600.0 {
                if let Err(e) = self.retention_sweep() {
                    service_warning("Retention sweep failed", &e);
                }
                last_sweep = now();
            }
            if let Err(e) = self.fire_due_wakeups() {
                service_warning("Wakeup processing failed", &e);
            }
            while running.len() < workers.max(1) {
                match self.claim_next() {
                    Ok(Some(claim)) => {
                        let engine = self.clone();
                        running.spawn(async move { engine.execute_claim(claim).await });
                    }
                    Ok(None) => break,
                    Err(e) => {
                        service_warning("Job claim failed", &e);
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        // Drain.
        let deadline = tokio::time::Instant::now() + drain;
        while !running.is_empty() {
            match tokio::time::timeout_at(deadline, running.join_next()).await {
                Ok(_) => {}
                Err(_) => {
                    running.abort_all();
                    while running.join_next().await.is_some() {}
                    // Release leases at once so recovery need not wait.
                    self.db.lock().unwrap().execute(
                        "UPDATE jobs SET lease_expires_at=0 WHERE owner=? AND state='claimed'",
                        [&*self.owner],
                    )?;
                    break;
                }
            }
        }
        let _ = std::fs::remove_file(self.root.join("service.json"));
        self.db
            .lock()
            .unwrap()
            .execute("DELETE FROM service_control", [])?;
        tracing::info!(target: "nodin::service", ok = result.is_ok(), "service stopped");
        result
    }

    /// Publish the running service's identity (0600).
    fn write_service_file(&self) -> Result<()> {
        let body = json!({"pid": std::process::id(), "owner": &*self.owner, "started": now(), "schema": SCHEMA_VERSION});
        let path = self.root.join("service.json");
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        use std::io::Write;
        options
            .open(&path)?
            .write_all(body.to_string().as_bytes())?;
        Ok(())
    }

    /// Service, job and wakeup status.
    pub fn service_status(&self) -> Result<Value> {
        let running = self.service_running();
        let info: Value = std::fs::read_to_string(self.root.join("service.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null);
        let db = self.db.lock().unwrap();
        let count = |sql: &str| -> Result<i64> { Ok(db.query_row(sql, [], |r| r.get(0))?) };
        Ok(json!({
            "running": running,
            "service": if running { info } else { Value::Null },
            "jobs": {
                "queued": count("SELECT COUNT(*) FROM jobs WHERE state='queued'")?,
                "claimed": count("SELECT COUNT(*) FROM jobs WHERE state='claimed'")?,
                "failed": count("SELECT COUNT(*) FROM jobs WHERE state='failed'")?,
            },
            "wakeups": {
                "pending": count("SELECT COUNT(*) FROM wakeups WHERE state='pending' AND kind!='schedule'")?,
                "schedules": count("SELECT COUNT(*) FROM wakeups WHERE kind='schedule'")?,
                "nextDue": db.query_row("SELECT MIN(due_at) FROM wakeups WHERE state='pending'", [], |r| r.get::<_, Option<f64>>(0))?,
            },
            "notice": if running { Value::Null } else { json!("Background service not running. Runs execute in the client that starts them and stop when it closes. Schedules and timer waits are inactive.") },
        }))
    }
}

/// A background failure of the service loop: logged (redacted) and echoed to stderr.
fn service_warning(context: &str, e: &anyhow::Error) {
    tracing::warn!(target: "nodin::service", error = %e, "{context}");
    eprintln!("{context}: {}", crate::logging::redact(&e.to_string()));
}
