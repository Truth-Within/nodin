//! Desktop shell: exposes the shared engine to the webview.
//!
//! Security-sensitive actions (granting folder, HTTP or credential access,
//! deleting a workflow or a credential) are *not* reachable through
//! `engine_call`. Each has its own command that asks the user in a native
//! dialog owned by Rust (ADR-006); folder paths come only from the native folder
//! picker. A script running in the webview therefore cannot grant itself access
//! or delete data without the user's confirmation.
use nodin_core::{Engine, Workflow};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Mutex,
};
use tauri::{Manager, RunEvent, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

/// What the close and quit guard needs to know.
#[derive(Default)]
struct Guard {
    /// The editor reports unsaved changes (and the workflow name) here.
    dirty: AtomicBool,
    dirty_name: Mutex<String>,
    /// Executions started by this window that have not finished.
    active_runs: AtomicUsize,
    /// Set once the user agreed to close, so the second close passes.
    close_confirmed: AtomicBool,
    /// Debug smoke instrumentation: how many times the guard asked.
    prompts: AtomicUsize,
}

/// Debug-only scripted answers for native dialogs (smoke suite only).
#[derive(Default)]
struct SmokeDialogs {
    answers: Mutex<Vec<bool>>,
    folder: Mutex<Option<PathBuf>>,
}

fn smoke_mode() -> bool {
    cfg!(debug_assertions) && std::env::var_os("NODIN_SMOKE_REPORT").is_some()
}

/// Ask a yes/no question in a native dialog. In the debug smoke suite the
/// answer comes from the scripted queue (default: accept).
fn confirm(app: &tauri::AppHandle, title: &str, body: &str, accept: &str) -> bool {
    if smoke_mode() {
        let state = app.state::<SmokeDialogs>();
        let mut answers = state.answers.lock().unwrap();
        return if answers.is_empty() {
            true
        } else {
            answers.remove(0)
        };
    }
    app.dialog()
        .message(body)
        .title(title)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            accept.to_owned(),
            "Cancel".to_owned(),
        ))
        .blocking_show()
}

fn pick_folder(app: &tauri::AppHandle) -> Option<PathBuf> {
    if smoke_mode() {
        return app.state::<SmokeDialogs>().folder.lock().unwrap().clone();
    }
    app.dialog()
        .file()
        .set_title("Choose the folder this workflow may access")
        .blocking_pick_folder()
        .and_then(|p| p.into_path().ok())
}

fn workflow_name(engine: &Engine, id: &str) -> String {
    engine
        .workflow(id)
        .map(|w| w.name)
        .unwrap_or_else(|_| id.to_owned())
}

fn cancelled() -> Value {
    json!({"cancelled": true})
}

/// Counts an execution as active for the close guard while it runs.
struct ActiveRun<'a>(&'a Guard);
impl<'a> ActiveRun<'a> {
    fn start(guard: &'a Guard) -> Self {
        guard.active_runs.fetch_add(1, Ordering::SeqCst);
        Self(guard)
    }
}
impl Drop for ActiveRun<'_> {
    fn drop(&mut self) {
        self.0.active_runs.fetch_sub(1, Ordering::SeqCst);
    }
}

#[tauri::command]
async fn engine_call(
    engine: tauri::State<'_, Engine>,
    guard: tauri::State<'_, Guard>,
    method: String,
    payload: Value,
) -> Result<Value, String> {
    let text = |key: &str| payload[key].as_str().unwrap_or_default().to_owned();
    async {
        Ok::<Value, anyhow::Error>(match method.as_str() {
            "credentials" => json!(engine.credentials()?),
            "credential_grants" => json!(engine.credential_grants()?),
            "credential_set" => {
                engine
                    .set_credential(
                        &text("id"),
                        nodin_core::SecretString::new(text("secret")),
                        payload["replace"].as_bool().unwrap_or(false),
                    )
                    .await?
            }
            // Revoking only narrows access, so it needs no confirmation.
            "credential_revoke" => {
                engine.revoke_credential(&text("workflow"), &text("credential"))?
            }
            "list" => json!(engine.list()?),
            "get" => serde_json::to_value(engine.workflow(&text("id"))?)?,
            "save" => {
                let w: Workflow = serde_json::from_value(payload.clone())?;
                engine.save(&w)?
            }
            "run" => {
                let _active = ActiveRun::start(&guard);
                engine.run(&text("id"), payload["input"].clone()).await?
            }
            "runs" => json!(engine.runs()?),
            // Read-only: returns one stored execution record unchanged.
            "run_get" => engine.run_record(&text("id"))?,
            // Engine validation without saving (same rules as save).
            "validate" => {
                let w: Workflow = serde_json::from_value(payload.clone())?;
                json!({"order": engine.validate_workflow(&w)?})
            }
            "cancel" => engine.cancel(&text("id"))?,
            "grants" => json!(engine.grants(payload["workflow"].as_str())?),
            "file_grants" => json!(engine.file_grants()?),
            "http_grants" => json!(engine.http_grants()?),
            "revoke_grant" => engine.revoke_grant(&text("id"))?,
            "audit" => json!(engine.audit_events(
                payload["workflow"].as_str(),
                payload["limit"].as_u64().unwrap_or(200) as usize,
            )?),
            "resume" => {
                let _active = ActiveRun::start(&guard);
                engine
                    .resume(
                        &text("id"),
                        payload["acknowledgeSideEffects"].as_bool().unwrap_or(false),
                    )
                    .await?
            }
            "approve" => {
                let _active = ActiveRun::start(&guard);
                engine.approve(&text("id")).await?
            }
            "integrations" => json!(engine.integrations()?),
            "plugins" => json!(engine.plugins()?),
            "plugin_install" => {
                let plugin: nodin_core::Plugin =
                    serde_json::from_value(payload["manifest"].clone())?;
                engine.install_plugin(&plugin, payload["replace"].as_bool().unwrap_or(false))?
            }
            "plugin_remove" => engine.remove_plugin(&text("id"))?,
            _ => return Err(anyhow::anyhow!("Unknown engine operation")),
        })
    }
    .await
    .map_err(|e| e.to_string())
}

/// Grant a folder chosen in the native folder picker, after native confirmation.
#[tauri::command]
async fn grant_folder(
    app: tauri::AppHandle,
    engine: tauri::State<'_, Engine>,
    workflow: String,
    alias: String,
    write: bool,
) -> Result<Value, String> {
    let name = workflow_name(&engine, &workflow);
    let Some(root) = pick_folder(&app) else {
        return Ok(cancelled());
    };
    let access = if write {
        "read files in it and create new files and folders (existing files are never overwritten)"
    } else {
        "read files in it"
    };
    let body = format!(
        "Allow the workflow \u{201c}{name}\u{201d} to {access}?\n\nFolder: {}\nAlias: {alias}\n\nThe grant covers the file nodes that use this alias as they are now. Changing what they access requires a new grant.",
        root.display()
    );
    if !confirm(&app, "Grant folder access", &body, "Grant access") {
        return Ok(cancelled());
    }
    engine
        .grant_folder(&workflow, &alias, &root, write)
        .map_err(|e| e.to_string())
}

/// Grant one HTTP origin, after native confirmation.
#[tauri::command]
async fn grant_http(
    app: tauri::AppHandle,
    engine: tauri::State<'_, Engine>,
    workflow: String,
    origin: String,
    methods: Vec<String>,
) -> Result<Value, String> {
    let name = workflow_name(&engine, &workflow);
    let changing = methods
        .iter()
        .any(|m| ["POST", "PUT", "PATCH", "DELETE"].contains(&m.as_str()));
    let body = format!(
        "Allow the workflow \u{201c}{name}\u{201d} to send {} requests to {origin}?{}\n\nRedirects are refused.",
        methods.join(", "),
        if changing { "\n\nPOST, PUT, PATCH and DELETE can change data on that server." } else { "" }
    );
    if !confirm(&app, "Grant HTTP access", &body, "Grant access") {
        return Ok(cancelled());
    }
    engine
        .grant_http(&workflow, &origin, &methods)
        .map_err(|e| e.to_string())
}

/// Let a workflow use a stored credential, after native confirmation.
#[tauri::command]
async fn grant_credential(
    app: tauri::AppHandle,
    engine: tauri::State<'_, Engine>,
    workflow: String,
    credential: String,
) -> Result<Value, String> {
    let name = workflow_name(&engine, &workflow);
    let body = format!(
        "Allow the workflow \u{201c}{name}\u{201d} to send the credential \u{201c}{credential}\u{201d} with its HTTP requests?\n\nThe credential is only sent over HTTPS (or to this computer) to the requests that use it now."
    );
    if !confirm(&app, "Grant credential use", &body, "Grant access") {
        return Ok(cancelled());
    }
    engine
        .grant_credential(&workflow, &credential)
        .map_err(|e| e.to_string())
}

/// Delete a workflow, after native confirmation.
#[tauri::command]
async fn delete_workflow(
    app: tauri::AppHandle,
    engine: tauri::State<'_, Engine>,
    workflow: String,
) -> Result<Value, String> {
    let name = workflow_name(&engine, &workflow);
    let body = format!(
        "Delete \u{201c}{name}\u{201d}?\n\nThis removes the workflow, its version history, its schedule and every folder, HTTP and credential grant it holds. Execution history is kept for review. This cannot be undone."
    );
    if !confirm(&app, "Delete workflow", &body, "Delete workflow") {
        return Ok(cancelled());
    }
    engine.delete_workflow(&workflow).map_err(|e| e.to_string())
}

/// Delete a stored credential from the OS store, after native confirmation.
#[tauri::command]
async fn delete_credential(
    app: tauri::AppHandle,
    engine: tauri::State<'_, Engine>,
    id: String,
) -> Result<Value, String> {
    let body = format!(
        "Delete the credential \u{201c}{id}\u{201d} from the operating-system credential store?\n\nEvery workflow grant for it is revoked. This cannot be undone."
    );
    if !confirm(&app, "Delete credential", &body, "Delete credential") {
        return Ok(cancelled());
    }
    engine
        .delete_credential(&id)
        .await
        .map_err(|e| e.to_string())
}

/// The editor reports whether it holds unsaved changes (for the close guard).
#[tauri::command]
fn set_unsaved(guard: tauri::State<'_, Guard>, dirty: bool, name: String) {
    guard.dirty.store(dirty, Ordering::SeqCst);
    *guard.dirty_name.lock().unwrap() = name;
}

/// Why closing now would lose work, or `None` when it is safe.
fn close_warning(guard: &Guard) -> Option<String> {
    let mut reasons = Vec::new();
    if guard.dirty.load(Ordering::SeqCst) {
        let name = guard.dirty_name.lock().unwrap().clone();
        reasons.push(format!(
            "\u{201c}{name}\u{201d} has unsaved changes, which will be lost."
        ));
    }
    let active = guard.active_runs.load(Ordering::SeqCst);
    if active > 0 {
        reasons.push(format!(
            "{active} execution(s) started in this window are still running. Closing interrupts them; they will need reviewed recovery."
        ));
    }
    (!reasons.is_empty()).then(|| reasons.join("\n\n"))
}

/// Ask before closing when work would be lost. Returns true to proceed.
fn confirm_close(app: &tauri::AppHandle) -> bool {
    let guard = app.state::<Guard>();
    if guard.close_confirmed.load(Ordering::SeqCst) {
        return true;
    }
    let Some(warning) = close_warning(&guard) else {
        return true;
    };
    guard.prompts.fetch_add(1, Ordering::SeqCst);
    let agreed = confirm(app, "Close nodin?", &warning, "Close anyway");
    if agreed {
        guard.close_confirmed.store(true, Ordering::SeqCst);
    }
    agreed
}

#[tauri::command]
fn smoke_enabled() -> bool {
    smoke_mode()
}
/// Debug smoke only: queue answers for the next native dialogs and set the
/// folder the picker returns.
#[tauri::command]
fn smoke_dialogs(
    state: tauri::State<'_, SmokeDialogs>,
    answers: Vec<bool>,
    folder: Option<String>,
) -> Result<(), String> {
    if !smoke_mode() {
        return Err("Smoke instrumentation disabled".into());
    }
    *state.answers.lock().unwrap() = answers;
    *state.folder.lock().unwrap() = folder.map(PathBuf::from);
    Ok(())
}
/// Debug smoke only: request a window close (as the title-bar button does) and
/// report whether the window survived and how often the guard asked.
#[tauri::command]
async fn smoke_request_close(app: tauri::AppHandle) -> Result<Value, String> {
    if !smoke_mode() {
        return Err("Smoke instrumentation disabled".into());
    }
    let window = app.get_webview_window("main").ok_or("No main window")?;
    window.close().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(|| {
        std::thread::sleep(std::time::Duration::from_millis(300))
    })
    .await
    .map_err(|e| e.to_string())?;
    let guard = app.state::<Guard>();
    Ok(json!({
        "open": app.get_webview_window("main").is_some(),
        "prompts": guard.prompts.load(Ordering::SeqCst),
        "activeRuns": guard.active_runs.load(Ordering::SeqCst),
    }))
}
#[tauri::command]
fn smoke_finish(app: tauri::AppHandle, report: Value) -> Result<(), String> {
    if !smoke_mode() {
        return Err("Smoke instrumentation disabled".into());
    }
    let path = std::env::var_os("NODIN_SMOKE_REPORT").ok_or("Missing report destination")?;
    std::fs::write(
        path,
        serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    app.state::<Guard>()
        .close_confirmed
        .store(true, Ordering::SeqCst);
    app.exit(if report["passed"] == true { 0 } else { 1 });
    Ok(())
}

pub fn run() {
    let engine = Engine::open(nodin_core::home())
        .expect("Cannot open nodin state")
        .with_actor("desktop");
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(engine)
        .manage(Guard::default())
        .manage(SmokeDialogs::default())
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle().clone();
                if app.state::<Guard>().close_confirmed.load(Ordering::SeqCst) {
                    return;
                }
                if close_warning(&app.state::<Guard>()).is_none() {
                    return;
                }
                // Keep the window and ask off the event loop thread.
                api.prevent_close();
                let window = window.clone();
                std::thread::spawn(move || {
                    if confirm_close(&app) {
                        let _ = window.destroy();
                    }
                });
            }
        })
        .invoke_handler(tauri::generate_handler![
            engine_call,
            grant_folder,
            grant_http,
            grant_credential,
            delete_workflow,
            delete_credential,
            set_unsaved,
            smoke_enabled,
            smoke_dialogs,
            smoke_request_close,
            smoke_finish
        ])
        .build(tauri::generate_context!())
        .expect("Desktop launch failed");
    app.run(|app, event| {
        // Quitting from the menu or keyboard (for example Cmd+Q) asks too.
        // Programmatic exits (`code` set) are the smoke suite or a confirmed close.
        if let RunEvent::ExitRequested {
            api, code: None, ..
        } = event
        {
            let guard = app.state::<Guard>();
            if guard.close_confirmed.load(Ordering::SeqCst) || close_warning(&guard).is_none() {
                return;
            }
            api.prevent_exit();
            let app = app.clone();
            std::thread::spawn(move || {
                if confirm_close(&app) {
                    app.exit(0);
                }
            });
        }
    });
}
