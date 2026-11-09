use nodin_core::{Engine, Workflow};
use serde_json::json;
use std::time::Instant;
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let engine = Engine::open(dir.path())?;
    let w: Workflow = serde_json::from_value(
        json!({"schemaVersion":1,"id":"bench","name":"Persisted mapping benchmark","nodes":[{"id":"map","type":"data.map","parameters":{"items":(0..1000).map(|x|json!({"x":x})).collect::<Vec<_>>(),"template":{"value":"{{item.x}}"}}}]}),
    )?;
    engine.save(&w)?;
    let mut samples = Vec::new();
    for _ in 0..100 {
        let start = Instant::now();
        let result = engine.run("bench", json!(null)).await?;
        anyhow::ensure!(
            result["status"] == "succeeded",
            "Benchmark execution failed"
        );
        samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(f64::total_cmp);
    println!(
        "{}",
        serde_json::to_string_pretty(
            &json!({"platform":std::env::consts::OS,"arch":std::env::consts::ARCH,"profile":if cfg!(debug_assertions){"debug"}else{"release"},"workload":"100 persisted runs, each mapping 1000 JSON items; SQLite checkpoints included","runs":100,"mean_ms":samples.iter().sum::<f64>()/100.0,"p50_ms":samples[49],"p95_ms":samples[94],"note":"Single-host microbenchmark, not a comparative claim or production capacity guarantee"})
        )?
    );
    Ok(())
}
