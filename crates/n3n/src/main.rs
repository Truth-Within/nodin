use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use nodin_core::Engine;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    process::{Command, Stdio},
};
#[derive(Parser)]
#[command(name = "n3n", version, about = "NodusWithin native automation CLI")]
struct Cli {
    #[arg(long, global = true)]
    json: bool,
    #[arg(long, global = true)]
    home: Option<PathBuf>,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    Credentials {
        #[command(subcommand)]
        command: CredentialAction,
    },
    Permissions {
        #[command(subcommand)]
        command: PermissionAction,
    },
    Doctor,
    Up {
        #[arg(long)]
        detach: bool,
    },
    #[command(hide = true)]
    Serve,
    Dev,
    Workflow {
        #[command(subcommand)]
        command: WorkflowAction,
    },
    Runs {
        #[command(subcommand)]
        command: Option<RunAction>,
    },
    Engine {
        #[command(subcommand)]
        command: EngineAction,
    },
    Integrations {
        #[command(subcommand)]
        command: ListAction,
    },
    Plugins {
        #[command(subcommand)]
        command: PluginAction,
    },
    /// The plugin trust store: publisher keys you trust explicitly.
    Trust {
        #[command(subcommand)]
        command: TrustAction,
    },
    /// The expression language (ADR-007).
    Expr {
        #[command(subcommand)]
        command: ExprAction,
    },
    /// Node types from the registry, including installed plugins.
    Nodes {
        #[command(subcommand)]
        command: NodeAction,
    },
}
#[derive(Subcommand)]
enum TrustAction {
    List,
    /// Trust a publisher key (hex ed25519 public key) under a name.
    Add {
        name: String,
        public_key: String,
    },
    /// Stop trusting a key; its plugins stop running.
    Remove {
        key_id: String,
    },
    /// Revoke a key: its packages can no longer be installed or run.
    Revoke {
        key_id: String,
        #[arg(long, default_value = "")]
        reason: String,
    },
    /// Remove a key revocation (audited).
    Unrevoke {
        key_id: String,
    },
}
#[derive(Subcommand)]
enum NodeAction {
    /// List every node type with version, category, ports and capabilities.
    List,
    /// Describe one node type (`kind`, `kind@version` or `plugin.<id>`),
    /// including its parameter and output schemas.
    Describe { kind: String },
    /// Print the generated Markdown reference for the built-in node types.
    Docs,
}
#[derive(Subcommand)]
enum CredentialAction {
    List,
    Set {
        id: String,
        #[arg(long)]
        stdin: bool,
        #[arg(long)]
        replace: bool,
    },
    Delete {
        id: String,
    },
    Grant {
        workflow: String,
        credential: String,
    },
    Revoke {
        workflow: String,
        credential: String,
    },
    Grants,
}
#[derive(Subcommand)]
enum PermissionAction {
    /// Grant HTTP access to one origin. A workflow may hold grants for several origins.
    GrantHttp {
        id: String,
        origin: String,
        #[arg(long, value_delimiter = ',', default_value = "GET")]
        methods: Vec<String>,
    },
    /// Revoke HTTP grants of a workflow (all origins unless --origin is given).
    RevokeHttp {
        id: String,
        #[arg(long)]
        origin: Option<String>,
    },
    /// List HTTP grants.
    HttpList,
    /// List folder grants.
    List,
    /// Grant a folder. File nodes choose it with the `folder` parameter
    /// (nodes without one use the alias `default`). Write access is explicit.
    GrantFiles {
        id: String,
        root: PathBuf,
        #[arg(long)]
        write: bool,
        #[arg(long, default_value = "default")]
        alias: String,
    },
    /// Revoke folder grants of a workflow (all aliases unless --alias is given).
    RevokeFiles {
        id: String,
        #[arg(long)]
        alias: Option<String>,
    },
    /// List every grant with its id, capability, scope and state.
    Grants {
        /// Only grants of this workflow.
        workflow: Option<String>,
    },
    /// Revoke one grant by id (see `permissions grants`).
    Revoke { grant: String },
    /// Show the append-only audit log, newest first.
    Audit {
        #[arg(long)]
        workflow: Option<String>,
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
}
#[derive(Subcommand)]
enum RunAction {
    Resume {
        id: String,
        #[arg(long)]
        acknowledge_side_effects: bool,
    },
    List,
    Get {
        id: String,
    },
    Approve {
        id: String,
    },
    Cancel {
        id: String,
    },
    /// Continue a run paused on a wait node (waiting_timer or waiting_event).
    ResumeWait {
        id: String,
        wait_id: String,
        /// JSON value that becomes the wait node's output.
        #[arg(long)]
        payload: Option<String>,
        /// Resume a timer wait before it is due.
        #[arg(long)]
        early: bool,
    },
    /// Resume an event wait by its token, read from standard input so it
    /// does not appear in the process list or shell history.
    ResumeToken {
        #[arg(long)]
        payload: Option<String>,
    },
}
#[derive(Subcommand)]
enum ExprAction {
    /// Evaluate an expression (pure: no files, network, clock or credentials).
    Eval {
        expression: String,
        /// JSON environment: an object with input, nodes, vars or variables,
        /// or any other value, which becomes `input`.
        #[arg(long)]
        input: Option<String>,
        #[arg(long)]
        strict: bool,
        #[arg(long, default_value_t = nodin_core::expr::LATEST)]
        language: u64,
    },
}
#[derive(Subcommand)]
enum EngineAction {
    Stop,
}
#[derive(Subcommand)]
enum ListAction {
    List,
}
#[derive(Subcommand)]
enum PluginAction {
    /// Installed plugins with their trust state.
    List,
    /// Install a signed package (from a trusted key) or, with
    /// --allow-unsigned, an unsigned schema-1 manifest ("local unsigned data-only").
    Install {
        path: PathBuf,
        #[arg(long)]
        replace: bool,
        /// Development mode: explicitly trust an unsigned schema-1 manifest.
        #[arg(long)]
        allow_unsigned: bool,
    },
    Remove {
        id: String,
    },
    Validate {
        path: PathBuf,
    },
    /// Create a publisher signing key file (refuses to overwrite).
    Keygen {
        #[arg(long)]
        out: PathBuf,
    },
    /// Sign a schema-2 manifest into a package.
    Sign {
        manifest: PathBuf,
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Revoke a plugin id: it can no longer be installed or run.
    Revoke {
        id: String,
        #[arg(long, default_value = "")]
        reason: String,
    },
    /// Remove a plugin revocation (audited).
    Unrevoke {
        id: String,
    },
    /// The local revocation list (plugins and keys).
    Revocations,
}
#[derive(Subcommand)]
enum WorkflowAction {
    List,
    Import {
        path: PathBuf,
    },
    Export {
        id: String,
    },
    Validate {
        id: String,
    },
    Run {
        id: String,
        #[arg(long, default_value = "null")]
        input: String,
    },
    Unschedule {
        id: String,
    },
    /// Delete a workflow, its version history, schedule and permission grants.
    /// Execution history is kept.
    Delete {
        id: String,
        /// Confirm the deletion.
        #[arg(long)]
        yes: bool,
    },
    Schedule {
        id: String,
        #[arg(long)]
        every: f64,
    },
}
#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("{}", json!({"error":e.to_string()}));
        std::process::exit(1)
    }
}
async fn run() -> Result<()> {
    let cli = Cli::parse();
    let root = cli.home.unwrap_or_else(nodin_core::home);
    let engine = Engine::open(&root)?.with_actor("cli");
    let value = match cli.command {
        Action::Credentials { command } => match command {
            CredentialAction::List => json!(engine.credentials()?),
            CredentialAction::Grants => json!(engine.credential_grants()?),
            CredentialAction::Grant {
                workflow,
                credential,
            } => engine.grant_credential(&workflow, &credential)?,
            CredentialAction::Revoke {
                workflow,
                credential,
            } => engine.revoke_credential(&workflow, &credential)?,
            CredentialAction::Delete { id } => engine.delete_credential(&id).await?,
            CredentialAction::Set { id, stdin, replace } => {
                let secret = if stdin {
                    use std::io::Read;
                    let mut secret = zeroize::Zeroizing::new(String::new());
                    std::io::stdin().take(4098).read_to_string(&mut secret)?;
                    if secret.len() > 4097 {
                        bail!("Credential input exceeds limit")
                    }
                    if secret.ends_with('\n') {
                        secret.pop();
                        if secret.ends_with('\r') {
                            secret.pop();
                        }
                    }
                    secret
                } else {
                    zeroize::Zeroizing::new(rpassword::prompt_password("Bearer token (hidden): ")?)
                };
                engine.set_credential(&id, secret, replace).await?
            }
        },
        Action::Permissions { command } => match command {
            PermissionAction::GrantHttp {
                id,
                origin,
                methods,
            } => engine.grant_http(&id, &origin, &methods)?,
            PermissionAction::RevokeHttp { id, origin } => {
                engine.revoke_http_origin(&id, origin.as_deref())?
            }
            PermissionAction::HttpList => json!(engine.http_grants()?),
            PermissionAction::List => json!(engine.file_grants()?),
            PermissionAction::GrantFiles {
                id,
                root,
                write,
                alias,
            } => engine.grant_folder(&id, &alias, &root, write)?,
            PermissionAction::RevokeFiles { id, alias } => {
                engine.revoke_folder(&id, alias.as_deref())?
            }
            PermissionAction::Grants { workflow } => json!(engine.grants(workflow.as_deref())?),
            PermissionAction::Revoke { grant } => engine.revoke_grant(&grant)?,
            PermissionAction::Audit { workflow, limit } => {
                json!(engine.audit_events(workflow.as_deref(), limit)?)
            }
        },
        Action::Doctor => {
            let mut report = engine.doctor()?;
            report["product"] = json!("nodin");
            report["architecture"] = json!("NodusWithin");
            report["version"] = json!(env!("CARGO_PKG_VERSION"));
            report["engine"] = json!("Rust/Tokio");
            report["database"] = json!(root.join("nodin-rust.sqlite"));
            report["platform"] = json!(std::env::consts::OS);
            report["cpu"] = json!(std::env::consts::ARCH);
            report["nodeRequired"] = json!(false);
            println!("{}", serde_json::to_string_pretty(&report)?);
            if report["ok"] != true {
                std::process::exit(3)
            }
            return Ok(());
        }
        Action::Workflow { command } => match command {
            WorkflowAction::List => json!(engine.list()?),
            WorkflowAction::Import { path } => {
                let bytes = std::fs::read(path)?;
                if bytes.len() > 4 * 1024 * 1024 {
                    bail!("Workflow exceeds 4 MiB")
                };
                engine.import_workflow(&serde_json::from_slice(&bytes)?)?
            }
            WorkflowAction::Export { id } => engine.export_workflow(&id)?,
            WorkflowAction::Validate { id } => {
                json!({"order":engine.validate_workflow(&engine.workflow(&id)?)?})
            }
            WorkflowAction::Run { id, input } => {
                let result = engine
                    .run(&id, serde_json::from_str::<Value>(&input)?)
                    .await?;
                println!("{}", serde_json::to_string_pretty(&result)?);
                if result["status"] != "succeeded" {
                    std::process::exit(2)
                };
                return Ok(());
            }
            WorkflowAction::Schedule { id, every } => engine.schedule(&id, every)?,
            WorkflowAction::Unschedule { id } => engine.unschedule(&id)?,
            WorkflowAction::Delete { id, yes } => {
                if !yes {
                    bail!("Deleting '{id}' removes its definition, version history, schedule and permission grants; execution history is kept. Re-run with --yes to confirm")
                }
                engine.delete_workflow(&id)?
            }
        },
        Action::Runs { command } => match command.unwrap_or(RunAction::List) {
            RunAction::Resume {
                id,
                acknowledge_side_effects,
            } => {
                let result = engine.resume(&id, acknowledge_side_effects).await?;
                if result["status"] != "succeeded" {
                    println!("{}", result);
                    std::process::exit(2);
                }
                result
            }
            RunAction::List => json!(engine.runs()?),
            RunAction::Get { id } => engine.run_record(&id)?,
            RunAction::Cancel { id } => engine.cancel(&id)?,
            RunAction::Approve { id } => {
                let result = engine.approve(&id).await?;
                println!("{}", serde_json::to_string_pretty(&result)?);
                if result["status"] != "succeeded" {
                    std::process::exit(2)
                }
                return Ok(());
            }
            RunAction::ResumeWait {
                id,
                wait_id,
                payload,
                early,
            } => {
                let payload = payload.map(|p| serde_json::from_str(&p)).transpose()?;
                engine.resume_wait(&id, &wait_id, payload, early).await?
            }
            RunAction::ResumeToken { payload } => {
                let payload = payload.map(|p| serde_json::from_str(&p)).transpose()?;
                let mut token = zeroize::Zeroizing::new(String::new());
                std::io::stdin().read_line(&mut token)?;
                engine.resume_wait_token(token.trim(), payload).await?
            }
        },
        Action::Expr {
            command:
                ExprAction::Eval {
                    expression,
                    input,
                    strict,
                    language,
                },
        } => {
            if !(1..=nodin_core::expr::LATEST).contains(&language) {
                anyhow::bail!(
                    "Expression language must be 1 to {}",
                    nodin_core::expr::LATEST
                )
            }
            let data: serde_json::Value = match input {
                Some(text) => serde_json::from_str(&text)?,
                None => serde_json::Value::Null,
            };
            let known = ["input", "nodes", "vars", "variables"];
            let env = match &data {
                serde_json::Value::Object(o)
                    if !o.is_empty() && o.keys().all(|k| known.contains(&k.as_str())) =>
                {
                    data
                }
                _ => json!({"input": data}),
            };
            let options = nodin_core::expr::Options::language(language, strict);
            json!({"value": nodin_core::expr::evaluate(&expression, &env, &options)?})
        }
        Action::Engine {
            command: EngineAction::Stop,
        } => engine.stop_service()?,
        Action::Integrations { .. } => json!(engine.integrations()?),
        Action::Trust { command } => match command {
            TrustAction::List => json!(engine.trusted_keys()?),
            TrustAction::Add { name, public_key } => engine.trust_key(&name, &public_key)?,
            TrustAction::Remove { key_id } => engine.untrust_key(&key_id)?,
            TrustAction::Revoke { key_id, reason } => engine.revoke("key", &key_id, &reason)?,
            TrustAction::Unrevoke { key_id } => engine.unrevoke("key", &key_id)?,
        },
        Action::Nodes { command } => match command {
            NodeAction::List => json!(engine
                .node_catalog()?
                .into_iter()
                .map(|mut d| {
                    let o = d.as_object_mut().unwrap();
                    o.remove("parameters");
                    o.remove("output");
                    d
                })
                .collect::<Vec<_>>()),
            NodeAction::Describe { kind } => engine.node_type(&kind)?,
            NodeAction::Docs => {
                print!("{}", nodin_core::registry::reference_markdown());
                return Ok(());
            }
        },
        Action::Plugins { command } => match command {
            PluginAction::List => json!(engine.plugins()?),
            PluginAction::Remove { id } => engine.remove_plugin(&id)?,
            PluginAction::Install {
                path,
                replace,
                allow_unsigned,
            } => {
                let value = read_json_limited(&path)?;
                if value.get("format").is_some() {
                    engine.install_package(&value, replace)?
                } else if allow_unsigned {
                    engine.install_unsigned_plugin(&serde_json::from_value(value)?, replace)?
                } else {
                    bail!(
                        "{} is an unsigned manifest. Install a signed package, or pass --allow-unsigned to trust it explicitly (development mode)",
                        path.display()
                    )
                }
            }
            PluginAction::Keygen { out } => {
                let key = nodin_core::trust::generate_key();
                write_new_private(&out, &serde_json::to_vec_pretty(&key)?)?;
                json!({"keyId": key["keyId"], "publicKey": key["publicKey"], "keyFile": out})
            }
            PluginAction::Sign { manifest, key, out } => {
                let key = read_json_limited(&key)?;
                let package = nodin_core::trust::sign(&read_plugin(manifest)?, &key)?;
                write_new(&out, &serde_json::to_vec_pretty(&package)?)?;
                json!({"package": out, "keyId": package["signature"]["keyId"], "contentHash": package["signature"]["contentHash"]})
            }
            PluginAction::Revoke { id, reason } => engine.revoke("plugin", &id, &reason)?,
            PluginAction::Unrevoke { id } => engine.unrevoke("plugin", &id)?,
            PluginAction::Revocations => json!(engine.revocations()?),
            PluginAction::Validate { path } => {
                let plugin = read_plugin(path)?;
                plugin.validate()?;
                json!({"valid":true,"id":plugin.id})
            }
        },
        Action::Serve => {
            engine.serve().await?;
            return Ok(());
        }
        Action::Up { detach } => {
            if !detach {
                engine.serve().await?;
                return Ok(());
            }
            if engine.lock_service().is_err() {
                json!({"status":"already_running"})
            } else {
                let log = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(root.join("rust-engine.log"))?;
                let mut command = Command::new(std::env::current_exe()?);
                command
                    .arg("--home")
                    .arg(&root)
                    .arg("serve")
                    .stdin(Stdio::null())
                    .stdout(log.try_clone()?)
                    .stderr(log);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    detach_standard_handles()?;
                    command.creation_flags(0x08000000);
                }
                let mut child = command.spawn()?;
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                if let Some(status) = child.try_wait()? {
                    bail!("Engine failed to start: {status}")
                }
                json!({"status":"started","pid":child.id()})
            }
        }
        Action::Dev => {
            let status = Command::new(if cfg!(windows) { "npm.cmd" } else { "npm" })
                .args(["run", "dev"])
                .status()?;
            if !status.success() {
                bail!("Desktop development launcher failed")
            };
            return Ok(());
        }
    };
    println!("{}", serde_json::to_string_pretty(&value)?);
    Ok(())
}
fn read_json_limited(path: &std::path::Path) -> Result<Value> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(512 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 512 * 1024 {
        bail!("File exceeds 512 KiB")
    }
    Ok(serde_json::from_slice(&bytes)?)
}
fn write_new(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .context("Refusing to overwrite an existing file")?;
    file.write_all(bytes)?;
    Ok(())
}
/// Write a secret key file readable only by the current user (Unix mode
/// 0600; on Windows the file inherits the user profile's ACL).
fn write_new_private(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .context("Refusing to overwrite an existing file")?;
    file.write_all(bytes)?;
    Ok(())
}
fn read_plugin(path: PathBuf) -> Result<nodin_core::Plugin> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(256 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 256 * 1024 {
        bail!("Plugin manifest exceeds 256 KiB")
    }
    Ok(serde_json::from_slice(&bytes)?)
}

// A service must not inherit the launcher's capture pipes: their readers wait
// for EOF until every inherited writer closes, even after the launcher exits.
#[cfg(windows)]
fn detach_standard_handles() -> Result<()> {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    #[link(name = "kernel32")]
    extern "system" {
        fn SetHandleInformation(handle: *mut c_void, mask: u32, flags: u32) -> i32;
    }
    for handle in [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ] {
        if !handle.is_null() && handle as isize != -1 {
            // SAFETY: these are live standard handles. Only HANDLE_FLAG_INHERIT
            // is cleared; the handles are neither closed nor transferred.
            if unsafe { SetHandleInformation(handle, 1, 0) } == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
        }
    }
    Ok(())
}
