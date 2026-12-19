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
        let mut r = self.run_record(id)?;
        let prior = r["status"].as_str().unwrap_or_default().to_owned();
        if !["running", "failed", "timed_out"].contains(&prior.as_str()) {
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
        let event = json!({"at":now(),"previousStatus":prior,"acknowledgedSideEffects":true,"nodes":previous_nodes,"error":r["error"].clone()});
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
        for key in ["error", "finished", "waitingNode", "waitingScope"] {
            r.as_object_mut().unwrap().remove(key);
        }
        self.checkpoint(&r)?;
        self.execute_run(w, r["input"].clone(), r).await
    }
}
