//! Workflow lifecycle operations beyond save/load.
//!
//! Deletion policy: a workflow definition, its version history, its schedule
//! and every local permission grant bound to it (folder, HTTP, credential) are
//! removed in one SQLite transaction. Execution history is retained: each run
//! keeps its own immutable workflow snapshot and stays inspectable. Stored
//! credential secrets are global and are not touched.
use super::*;

impl Engine {
    /// Delete a workflow atomically. Refused while any of its executions is
    /// waiting for approval or is actively running in some client (the
    /// per-run OS lease is held). Interrupted runs do not block deletion.
    pub fn delete_workflow(&self, id: &str) -> Result<Value> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let exists: i64 = tx.query_row("SELECT COUNT(*) FROM workflows WHERE id=?", [id], |r| {
            r.get(0)
        })?;
        if exists != 1 {
            bail!("Workflow not found")
        }
        let waiting: i64 = tx.query_row(
            "SELECT COUNT(*) FROM runs WHERE workflow_id=? AND status='waiting_approval'",
            [id],
            |r| r.get(0),
        )?;
        if waiting > 0 {
            bail!("Workflow has {waiting} execution(s) waiting for approval; approve or cancel them before deleting")
        }
        let running: Vec<String> = {
            let mut query =
                tx.prepare("SELECT id FROM runs WHERE workflow_id=? AND status='running'")?;
            let rows = query.query_map([id], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        // A held lease means a live client is executing the run right now.
        let live = running
            .iter()
            .filter(|run| self.lock_run(run).is_err())
            .count();
        if live > 0 {
            bail!("Workflow has {live} execution(s) running now; wait for them to finish or cancel them before deleting")
        }
        let versions = tx.execute("DELETE FROM versions WHERE id=?", [id])?;
        let schedules = tx.execute("DELETE FROM schedules WHERE id=?", [id])?;
        let file_grants = tx.execute("DELETE FROM file_grants WHERE id=?", [id])?;
        let http_grants = tx.execute("DELETE FROM http_grants WHERE id=?", [id])?;
        let credential_grants =
            tx.execute("DELETE FROM credential_grants WHERE workflow=?", [id])?;
        tx.execute("DELETE FROM workflows WHERE id=?", [id])?;
        let runs_retained: i64 =
            tx.query_row("SELECT COUNT(*) FROM runs WHERE workflow_id=?", [id], |r| {
                r.get(0)
            })?;
        tx.commit()?;
        Ok(json!({
            "id": id,
            "deleted": true,
            "versionsRemoved": versions,
            "scheduleRemoved": schedules > 0,
            "grantsRevoked": {"files": file_grants, "http": http_grants, "credentials": credential_grants},
            "runsRetained": runs_retained,
        }))
    }
}
