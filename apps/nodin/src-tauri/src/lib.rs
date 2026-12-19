use nodin_core::{Engine, Workflow};
use serde_json::{json, Value};
#[tauri::command]
async fn engine_call(
    engine: tauri::State<'_, Engine>,
    method: String,
    payload: Value,
) -> Result<Value, String> {
    async {
        Ok::<Value, anyhow::Error>(match method.as_str() {
            "credentials" => json!(engine.credentials()?),
            "credential_grants" => json!(engine.credential_grants()?),
            "credential_set" => {
                engine
                    .set_credential(
                        payload["id"].as_str().unwrap_or_default(),
                        nodin_core::SecretString::new(
                            payload["secret"].as_str().unwrap_or_default().to_owned(),
                        ),
                        payload["replace"].as_bool().unwrap_or(false),
                    )
                    .await?
            }
            "credential_delete" => {
                engine
                    .delete_credential(payload["id"].as_str().unwrap_or_default())
                    .await?
            }
            "credential_grant" => engine.grant_credential(
                payload["workflow"].as_str().unwrap_or_default(),
                payload["credential"].as_str().unwrap_or_default(),
            )?,
            "credential_revoke" => engine.revoke_credential(
                payload["workflow"].as_str().unwrap_or_default(),
                payload["credential"].as_str().unwrap_or_default(),
            )?,
            "list" => json!(engine.list()?),
            "get" => {
                serde_json::to_value(engine.workflow(payload["id"].as_str().unwrap_or_default())?)?
            }
            "save" => {
                let w: Workflow = serde_json::from_value(payload)?;
                engine.save(&w)?
            }
            "run" => {
                engine
                    .run(
                        payload["id"].as_str().unwrap_or_default(),
                        payload["input"].clone(),
                    )
                    .await?
            }
            "runs" => json!(engine.runs()?),
            // Read-only: returns one stored execution record unchanged.
            "run_get" => engine.run_record(payload["id"].as_str().unwrap_or_default())?,
            // Engine validation without saving (same rules as save).
            "validate" => {
                let w: Workflow = serde_json::from_value(payload)?;
                json!({"order": engine.validate_workflow(&w)?})
            }
            "delete" => engine.delete_workflow(payload["id"].as_str().unwrap_or_default())?,
            "cancel" => engine.cancel(payload["id"].as_str().unwrap_or_default())?,
            "file_grants" => json!(engine.file_grants()?),
            "http_grants" => json!(engine.http_grants()?),
            "grant_http" => {
                let methods: Vec<String> = serde_json::from_value(payload["methods"].clone())?;
                engine.grant_http(
                    payload["id"].as_str().unwrap_or_default(),
                    payload["origin"].as_str().unwrap_or_default(),
                    &methods,
                )?
            }
            "revoke_http" => engine.revoke_http(payload["id"].as_str().unwrap_or_default())?,
            "grant_files" => engine.grant_files(
                payload["id"].as_str().unwrap_or_default(),
                std::path::Path::new(payload["root"].as_str().unwrap_or_default()),
                payload["write"].as_bool().unwrap_or(false),
            )?,
            "revoke_files" => engine.revoke_files(payload["id"].as_str().unwrap_or_default())?,
            "resume" => {
                engine
                    .resume(
                        payload["id"].as_str().unwrap_or_default(),
                        payload["acknowledgeSideEffects"].as_bool().unwrap_or(false),
                    )
                    .await?
            }
            "approve" => {
                engine
                    .approve(payload["id"].as_str().unwrap_or_default())
                    .await?
            }
            "integrations" => json!(engine.integrations()?),
            "plugins" => json!(engine.plugins()?),
            "plugin_install" => {
                let plugin: nodin_core::Plugin =
                    serde_json::from_value(payload["manifest"].clone())?;
                engine.install_plugin(&plugin, payload["replace"].as_bool().unwrap_or(false))?
            }
            "plugin_remove" => engine.remove_plugin(payload["id"].as_str().unwrap_or_default())?,
            _ => return Err(anyhow::anyhow!("Unknown engine operation")),
        })
    }
    .await
    .map_err(|e| e.to_string())
}
#[tauri::command]
fn smoke_enabled() -> bool {
    cfg!(debug_assertions) && std::env::var_os("NODIN_SMOKE_REPORT").is_some()
}
#[tauri::command]
fn smoke_finish(app: tauri::AppHandle, report: Value) -> Result<(), String> {
    if !smoke_enabled() {
        return Err("Smoke instrumentation disabled".into());
    }
    let path = std::env::var_os("NODIN_SMOKE_REPORT").ok_or("Missing report destination")?;
    std::fs::write(
        path,
        serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    app.exit(if report["passed"] == true { 0 } else { 1 });
    Ok(())
}
pub fn run() {
    tauri::Builder::default()
        .manage(Engine::open(nodin_core::home()).expect("Cannot open nodin state"))
        .invoke_handler(tauri::generate_handler![
            engine_call,
            smoke_enabled,
            smoke_finish
        ])
        .run(tauri::generate_context!())
        .expect("Desktop launch failed");
}
