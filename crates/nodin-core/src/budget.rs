//! Execution budgets (H1; TARGET_ARCHITECTURE §3.3).
//!
//! The engine enforces every budget itself; a node cannot raise or bypass
//! them. Exhausting one stops the run with `errorCode: "budget_exceeded"`
//! and a `budget` object (`kind`, `limit`, `used`) in the record and in the
//! `run.failed` event. Budget errors are never retried and never routed to
//! an error port. Completed work stays in the record, so a run stopped by a
//! budget can be inspected and, after review, resumed (counters carry over).
//!
//! | Budget | Setting | Default | Cap |
//! |---|---|---|---|
//! | node executions (attempts) per run | `settings.budgets.maxNodeExecutions` | 100 000 | 10 000 000 |
//! | accumulated node output per run | `settings.budgets.maxOutputBytes` | 64 MiB | 1 GiB |
//! | checkpoints per run | `settings.budgets.maxCheckpoints` | 1 000 000 | 10 000 000 |
//! | concurrent nodes per frame | `settings.concurrency` | 1 (sequential) | 32 |
//! | concurrent nodes per process | engine | [`GLOBAL_CONCURRENCY`] | — |
//! | run wall time | `settings.timeout` | 3600 s | 86 400 s |
//! | node wall time | node `timeout` | the run's | 86 400 s |
//! | node output | — | 4 MiB | — |
//! | loop iterations | `maxIterations` | 1000 | 10 000 |
//! | sub-workflow depth | — | 8 | — |
//!
//! A wall-time stop keeps status `timed_out` (compatibility) and adds the
//! same `errorCode` and `budget`.
use super::*;

pub const DEFAULT_NODE_EXECUTIONS: u64 = 100_000;
pub const DEFAULT_OUTPUT_BYTES: u64 = 64 * 1024 * 1024;
pub const DEFAULT_CHECKPOINTS: u64 = 1_000_000;
pub const MAX_CONCURRENCY: u64 = 32;
/// Node handlers running at once in one engine process, across all runs.
pub const GLOBAL_CONCURRENCY: usize = 16;

#[derive(Debug, Clone)]
pub struct BudgetExceeded {
    pub kind: &'static str,
    pub limit: u64,
    pub used: u64,
    /// Node-local limits (loop iterations, sub-workflow depth) fail only
    /// their node, which an `error` connection can handle as in Milestone D.
    /// Run-wide budgets always stop the run.
    pub local: bool,
    pub message: Option<String>,
}
impl std::fmt::Display for BudgetExceeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.message {
            Some(m) => f.write_str(m),
            None => write!(
                f,
                "Execution budget exceeded: {} (limit {}, used {})",
                self.kind, self.limit, self.used
            ),
        }
    }
}
impl std::error::Error for BudgetExceeded {}
impl BudgetExceeded {
    pub fn to_json(&self) -> Value {
        json!({"kind": self.kind, "limit": self.limit, "used": self.used})
    }
}

/// A run-wide budget stop.
pub fn exceeded(kind: &'static str, limit: u64, used: u64) -> anyhow::Error {
    anyhow::Error::new(BudgetExceeded {
        kind,
        limit,
        used,
        local: false,
        message: None,
    })
}
/// A node-local limit, with its own message.
pub fn exceeded_locally(
    kind: &'static str,
    limit: u64,
    used: u64,
    message: String,
) -> anyhow::Error {
    anyhow::Error::new(BudgetExceeded {
        kind,
        limit,
        used,
        local: true,
        message: Some(message),
    })
}

/// The budget error inside `e`, if any.
pub fn find(e: &anyhow::Error) -> Option<BudgetExceeded> {
    e.downcast_ref::<BudgetExceeded>().cloned().or_else(|| {
        e.chain()
            .find_map(|c| c.downcast_ref::<BudgetExceeded>().cloned())
    })
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub node_executions: u64,
    pub output_bytes: u64,
    pub checkpoints: u64,
}

const CAPS: [(&str, u64); 3] = [
    ("maxNodeExecutions", 10_000_000),
    ("maxOutputBytes", 1024 * 1024 * 1024),
    ("maxCheckpoints", 10_000_000),
];

/// Check `settings.concurrency` and `settings.budgets` at save time.
pub fn check(w: &Workflow) -> Result<()> {
    if let Some(c) = w.settings.get("concurrency").filter(|v| !v.is_null()) {
        match c.as_u64() {
            Some(n) if (1..=MAX_CONCURRENCY).contains(&n) => {}
            _ => bail!("settings.concurrency must be a whole number from 1 to {MAX_CONCURRENCY}"),
        }
    }
    if let Some(policy) = w.settings.get("retention").filter(|v| !v.is_null()) {
        let Some(o) = policy.as_object() else {
            bail!("settings.retention must be an object")
        };
        for (key, value) in o {
            match key.as_str() {
                "maxAgeDays"
                    if value
                        .as_f64()
                        .is_some_and(|d| d.is_finite() && (0.0..=36500.0).contains(&d)) => {}
                "maxRuns"
                    if value
                        .as_u64()
                        .is_some_and(|n| (1..=10_000_000).contains(&n)) => {}
                "maxAgeDays" | "maxRuns" => bail!("settings.retention.{key} is out of range"),
                _ => bail!("Unknown retention setting settings.retention.{key}"),
            }
        }
    }
    if let Some(b) = w.settings.get("budgets").filter(|v| !v.is_null()) {
        let Some(o) = b.as_object() else {
            bail!("settings.budgets must be an object")
        };
        for (key, value) in o {
            let Some((_, cap)) = CAPS.iter().find(|(k, _)| k == key) else {
                bail!("Unknown budget settings.budgets.{key}")
            };
            match value.as_u64() {
                Some(n) if (1..=*cap).contains(&n) => {}
                _ => bail!("settings.budgets.{key} must be a whole number from 1 to {cap}"),
            }
        }
    }
    Ok(())
}

pub fn limits(w: &Workflow) -> Limits {
    let b = &w.settings["budgets"];
    let get = |k: &str, d: u64| b[k].as_u64().unwrap_or(d);
    Limits {
        node_executions: get("maxNodeExecutions", DEFAULT_NODE_EXECUTIONS),
        output_bytes: get("maxOutputBytes", DEFAULT_OUTPUT_BYTES),
        checkpoints: get("maxCheckpoints", DEFAULT_CHECKPOINTS),
    }
}

/// Concurrent nodes a workflow's frames may run.
pub fn concurrency(w: &Workflow) -> usize {
    w.settings["concurrency"]
        .as_u64()
        .unwrap_or(1)
        .clamp(1, MAX_CONCURRENCY) as usize
}

/// Add `amount` to the run's usage counter `key`; fail when it passes `limit`.
pub(crate) fn charge(r: &mut Value, key: &'static str, amount: u64, limit: u64) -> Result<()> {
    if !r["usage"].is_object() {
        r["usage"] = json!({});
    }
    let used = r["usage"][key].as_u64().unwrap_or(0) + amount;
    r["usage"][key] = json!(used);
    if used > limit {
        return Err(exceeded(key, limit, used));
    }
    Ok(())
}
