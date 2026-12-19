//! Desktop shell: exposes the shared engine to the webview.
//!
//! Scoped IPC (ADR-006): every engine operation is its own command with typed
//! arguments; there is no generic bridge. Security-sensitive actions (granting
//! folder, HTTP or credential access, deleting a workflow, a credential or a
//! plugin) ask the user in a native dialog owned by Rust; folder paths come only
//! from the native folder picker. A script running in the webview therefore
//! cannot grant itself access or delete data without the user's confirmation.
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
/// answer comes from the scripted queue; with no scripted answer it declines,
/// so script in the web view can never answer for the user.
fn confirm(app: &tauri::AppHandle, title: &str, body: &str, accept: &str) -> bool {
    if smoke_mode() {
        let state = app.state::<SmokeDialogs>();
        let mut answers = state.answers.lock().unwrap();
        return if answers.is_empty() {
            false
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

// Scoped IPC (ADR-006): one command per operation, each with typed
// arguments. Operations that grant access or delete data have their own
// commands below and ask for native confirmation.

type Res<T = Value> = Result<T, String>;
fn ok<T: serde::Serialize>(r: anyhow::Result<T>) -> Res {
    r.and_then(|v| Ok(serde_json::to_value(v)?))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn workflows_list(engine: tauri::State<'_, Engine>) -> Res {
    ok(engine.list())
}
#[tauri::command]
fn workflow_get(engine: tauri::State<'_, Engine>, id: String) -> Res {
    ok(engine.workflow(&id))
}
#[tauri::command]
fn workflow_save(engine: tauri::State<'_, Engine>, workflow: Workflow) -> Res {
    ok(engine.save(&workflow))
}
/// Engine validation without saving (same rules as save).
#[tauri::command]
fn workflow_validate(engine: tauri::State<'_, Engine>, workflow: Workflow) -> Res {
    ok(engine
        .validate_workflow(&workflow)
        .map(|order| json!({"order": order})))
}
#[tauri::command]
async fn workflow_run(
    engine: tauri::State<'_, Engine>,
    guard: tauri::State<'_, Guard>,
    id: String,
    input: Value,
) -> Res {
    let _active = ActiveRun::start(&guard);
    ok(engine.run(&id, input).await)
}
#[tauri::command]
fn runs_list(engine: tauri::State<'_, Engine>) -> Res {
    ok(engine.runs())
}
/// Read-only: returns one stored execution record unchanged.
#[tauri::command]
fn run_get(engine: tauri::State<'_, Engine>, id: String) -> Res {
    ok(engine.run_record(&id))
}
#[tauri::command]
fn run_cancel(engine: tauri::State<'_, Engine>, id: String) -> Res {
    ok(engine.cancel(&id))
}
#[tauri::command]
async fn run_resume(
    engine: tauri::State<'_, Engine>,
    guard: tauri::State<'_, Guard>,
    id: String,
    acknowledge_side_effects: bool,
) -> Res {
    let _active = ActiveRun::start(&guard);
    ok(engine.resume(&id, acknowledge_side_effects).await)
}
#[tauri::command]
async fn run_approve(
    engine: tauri::State<'_, Engine>,
    guard: tauri::State<'_, Guard>,
    id: String,
) -> Res {
    let _active = ActiveRun::start(&guard);
    ok(engine.approve(&id).await)
}
/// Continue a run paused on a wait node. The local user owns the database,
/// so the desktop resumes by wait id; external callers use the wait token.
#[tauri::command]
async fn run_resume_wait(
    engine: tauri::State<'_, Engine>,
    guard: tauri::State<'_, Guard>,
    id: String,
    wait_id: String,
    payload: Option<Value>,
    early: bool,
) -> Res {
    let _active = ActiveRun::start(&guard);
    ok(engine.resume_wait(&id, &wait_id, payload, early).await)
}
/// Pure expression preview for the editor: evaluated in Rust with the engine's
/// limits; it reads no files, network, clock or credentials.
#[tauri::command]
fn expr_eval(expression: String, env: Value, language: u64, strict: bool) -> Res {
    let result = (|| {
        if !(1..=nodin_core::expr::LATEST).contains(&language) {
            anyhow::bail!("Unsupported expression language {language}")
        }
        if expression.len() > nodin_core::expr::MAX_SOURCE {
            anyhow::bail!("Expression is too long")
        }
        let options = nodin_core::expr::Options::language(language, strict);
        let value = nodin_core::expr::evaluate(&expression, &env, &options)?;
        Ok(serde_json::json!({ "value": value }))
    })();
    ok(result)
}
#[tauri::command]
fn grants_list(engine: tauri::State<'_, Engine>, workflow: Option<String>) -> Res {
    ok(engine.grants(workflow.as_deref()))
}
#[tauri::command]
fn file_grants(engine: tauri::State<'_, Engine>) -> Res {
    ok(engine.file_grants())
}
#[tauri::command]
fn http_grants(engine: tauri::State<'_, Engine>) -> Res {
    ok(engine.http_grants())
}
/// Revoking only narrows access, so it needs no confirmation.
#[tauri::command]
fn grant_revoke(engine: tauri::State<'_, Engine>, id: String) -> Res {
    ok(engine.revoke_grant(&id))
}
#[tauri::command]
fn audit_events(
    engine: tauri::State<'_, Engine>,
    workflow: Option<String>,
    limit: Option<usize>,
) -> Res {
    ok(engine.audit_events(workflow.as_deref(), limit.unwrap_or(200)))
}
#[tauri::command]
fn credentials_list(engine: tauri::State<'_, Engine>) -> Res {
    ok(engine.credentials())
}
#[tauri::command]
fn credential_grants(engine: tauri::State<'_, Engine>) -> Res {
    ok(engine.credential_grants())
}
/// Stores a secret in the OS credential store. It grants nothing: using it
/// needs a confirmed credential grant.
#[tauri::command]
async fn credential_set(
    engine: tauri::State<'_, Engine>,
    id: String,
    secret: String,
    replace: bool,
) -> Res {
    ok(engine
        .set_credential(&id, nodin_core::SecretString::new(secret), replace)
        .await)
}
/// Revoking only narrows access, so it needs no confirmation.
#[tauri::command]
fn credential_revoke(
    engine: tauri::State<'_, Engine>,
    workflow: String,
    credential: String,
) -> Res {
    ok(engine.revoke_credential(&workflow, &credential))
}
/// Names of node types usable in the editor (built-ins and usable plugins).
#[tauri::command]
fn node_types(engine: tauri::State<'_, Engine>) -> Res {
    ok(engine.integrations())
}
/// Full registry catalogue: descriptors with parameter schemas.
#[tauri::command]
fn node_catalog(engine: tauri::State<'_, Engine>) -> Res {
    ok(engine.node_catalog())
}
#[tauri::command]
fn plugins_list(engine: tauri::State<'_, Engine>) -> Res {
    ok(engine.plugins())
}
/// Installs a signed package from a trusted key, or an unsigned data-only
/// manifest (schema 1) after native confirmation (DE-3 development mode).
/// Plugins are data only and gain no capabilities.
#[tauri::command]
async fn plugin_install(
    app: tauri::AppHandle,
    engine: tauri::State<'_, Engine>,
    manifest: Value,
    replace: bool,
) -> Res {
    if manifest.get("format").is_some() {
        return ok(engine.install_package(&manifest, replace));
    }
    let plugin: nodin_core::Plugin = serde_json::from_value(manifest).map_err(|e| e.to_string())?;
    plugin.validate().map_err(|e| e.to_string())?;
    let body = format!(
        "Install the unsigned plugin \u{201c}{}\u{201d} ({} {})?\n\nIt has no publisher signature, so nodin cannot tell who wrote it or whether it was changed. Only install manifests you wrote or reviewed yourself. Unsigned plugins are data-only and gain no access.",
        plugin.name, plugin.id, plugin.version
    );
    if !confirm(&app, "Install unsigned plugin", &body, "Install unsigned") {
        return Ok(cancelled());
    }
    ok(engine.install_unsigned_plugin(&plugin, replace))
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

/// Remove an installed plugin, after native confirmation. Workflows that use
/// it stop running until it is installed again.
#[tauri::command]
async fn plugin_remove(app: tauri::AppHandle, engine: tauri::State<'_, Engine>, id: String) -> Res {
    let body = format!(
        "Remove the plugin \u{201c}{id}\u{201d}?\n\nWorkflows that use it cannot run until it is installed again."
    );
    if !confirm(&app, "Remove plugin", &body, "Remove plugin") {
        return Ok(cancelled());
    }
    ok(engine.remove_plugin(&id))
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
    if let Err(e) = nodin_core::logging::init(&nodin_core::home(), "desktop") {
        eprintln!(
            "Logging unavailable: {}",
            nodin_core::logging::redact(&e.to_string())
        );
    }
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
            workflows_list,
            workflow_get,
            workflow_save,
            workflow_validate,
            workflow_run,
            runs_list,
            run_get,
            run_cancel,
            run_resume,
            run_approve,
            run_resume_wait,
            expr_eval,
            grants_list,
            file_grants,
            http_grants,
            grant_revoke,
            audit_events,
            credentials_list,
            credential_grants,
            credential_set,
            credential_revoke,
            node_types,
            node_catalog,
            plugins_list,
            plugin_install,
            plugin_remove,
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
