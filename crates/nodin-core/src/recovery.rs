use super::*;
impl Engine {
    pub(crate) fn lock_run(&self, id: &str) -> Result<File> {
        let id = uuid::Uuid::parse_str(id).context("Invalid execution identifier")?;
        let directory = self.root.join("run-locks");
        std::fs::create_dir_all(&directory)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join(format!("{id}.lock")))?;
        file.try_lock_exclusive().context(
            "Execution is active in another client; it cannot be resumed or approved concurrently",
        )?;
        Ok(file)
    }
    /// Resume an immutable snapshot only after explicit acknowledgement of uncertain side effects.
    pub async fn resume(&self, id: &str, acknowledge_side_effects: bool) -> Result<Value> {
        if !acknowledge_side_effects {
            bail!("Review the run first: interrupted operations may have external effects. Explicit acknowledgement is required to resume")
        }
        let _lease = self.lock_run(id)?;
        self.resume_claimed(id, true, None, false).await
    }
    /// Resume with the run lock held. `automatic` marks a recovery the
    /// service started because every in-flight node is idempotent.
    pub(crate) async fn resume_claimed(
        &self,
        id: &str,
        acknowledged: bool,
        job: Option<String>,
        automatic: bool,
    ) -> Result<Value> {
        let mut r = self.run_record(id)?;
        let prior = r["status"].as_str().unwrap_or_default().to_owned();
        if !["running", "failed", "timed_out", "interrupted"].contains(&prior.as_str()) {
            bail!("Only interrupted, failed or timed-out executions can resume; approvals use approve, cancelled runs stay cancelled")
        }
        if self.cancellation_requested(id)? {
            bail!("Cancellation was requested; this execution cannot resume")
        }
        let w: Workflow = serde_json::from_value(r["workflow"].clone())
            .context("Execution has no resumable snapshot")?;
        validate(&w)?;
        trust::ensure_usable(&self.db.lock().unwrap(), &w)?;
        registry::check_pins(&r)?;
        // Keep prior attempt evidence before unfinished nodes are retried.
        let previous_nodes = r["nodes"]
            .as_object()
            .context("Invalid node history")?
            .iter()
            .map(|(id, n)| {
                (
                    id.clone(),
                    json!({"status":n["status"],"attempts":n["attempts"],"error":n["error"]}),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let mut event = json!({"at":now(),"previousStatus":prior,"acknowledgedSideEffects":acknowledged,"nodes":previous_nodes,"error":r["error"].clone()});
        if automatic {
            event["automatic"] = json!(true);
        }
        if r.get("recoveries").is_none() {
            r["recoveries"] = json!([]);
        }
        let recovery = r["recoveries"]
            .as_array_mut()
            .context("Invalid recovery history")?;
        if recovery.len() >= 20 {
            bail!("Recovery history limit reached; create a reviewed new execution")
        }
        recovery.push(event);
        r["status"] = json!("running");
        for key in [
            "error",
            "errorCode",
            "budget",
            "finished",
            "waitingNode",
            "waitingScope",
        ] {
            r.as_object_mut().unwrap().remove(key);
        }
        let job = self.claim_run(&r, &prior, "resume", job, |tx| {
            Self::append_event(
                tx,
                id,
                "run.recovered",
                None,
                &json!({"from": prior, "automatic": automatic}),
            )
        })?;
        let input = r["input"].clone();
        self.under_lease(job, id.to_owned(), self.execute_run(w, input, r))
            .await
    }
}
