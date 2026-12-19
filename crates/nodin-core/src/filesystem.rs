//! Explicit grants are separate from portable workflow definitions.
use super::*;
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use std::io::{Read, Write};
const LIMIT: usize = 1024 * 1024;

impl Engine {
    pub(crate) async fn execute_file(
        &self,
        workflow: &Workflow,
        node: &Node,
        env: &Value,
        options: &expr::Options,
    ) -> Result<Value> {
        let alias = grants::node_folder(node);
        let grant = self
            .usable_grant(workflow, "fs", alias, "Filesystem")?
            .with_context(|| {
                if alias == grants::DEFAULT_ALIAS {
                    "Filesystem access denied: grant a folder explicitly".to_owned()
                } else {
                    format!(
                        "Filesystem access denied: no folder is granted under the alias '{alias}'"
                    )
                }
            })?;
        let root = grant.scope["root"]
            .as_str()
            .context("Invalid folder grant scope")?
            .to_owned();
        let writable = grant.capability == "fs.write";
        let kind = registry::base_kind(&node.kind).to_owned();
        if !writable && ["file.create", "file.mkdir"].contains(&kind.as_str()) {
            bail!("Filesystem grant is read-only")
        }
        let parameters = expr::resolve(&node.parameters, env, options)?;
        let path = parameters["path"]
            .as_str()
            .context("File node requires relative path")?
            .to_owned();
        if path.is_empty()
            || Path::new(&path).is_absolute()
            || Path::new(&path).components().any(|c| {
                matches!(
                    c,
                    std::path::Component::ParentDir | std::path::Component::Prefix(_)
                )
            })
        {
            bail!("File path must remain relative to the granted folder")
        }
        tokio::task::spawn_blocking(move || -> Result<Value> {
            let directory = Dir::open_ambient_dir(root, ambient_authority())?;
            Ok(match kind.as_str() {
                "file.read" => {
                    let file = directory.open(&path)?;
                    if !file.metadata()?.is_file() {bail!("Read requires a regular file")}
                    let mut bytes = Vec::new();
                    file.take((LIMIT+1) as u64).read_to_end(&mut bytes)?;
                    if bytes.len()>LIMIT {bail!("Text file exceeds 1 MiB")}
                    json!({"path":path,"text":String::from_utf8(bytes).context("File is not UTF-8")?})
                }
                "file.create" => {
                    let text = parameters["text"].as_str().context("Create requires text")?;
                    if text.len()>LIMIT {bail!("Text exceeds 1 MiB")}
                    let mut options = OpenOptions::new(); options.write(true).create_new(true);
                    let mut file = directory.open_with(&path, &options).context("Cannot create file; existing files are never overwritten")?;
                    file.write_all(text.as_bytes())?; file.sync_all()?;
                    json!({"path":path,"bytes":text.len(),"created":true})
                }
                "file.mkdir" => {directory.create_dir_all(&path)?;json!({"path":path,"created":true})}
                "file.list" => {
                    let mut names = Vec::new();
                    for entry in directory.read_dir(&path)? {
                        if names.len()>=1000 {bail!("Directory listing exceeds 1000 entries")}
                        names.push(entry?.file_name().to_string_lossy().into_owned());
                    }
                    names.sort();json!({"path":path,"entries":names})
                }
                _ => bail!("Unsupported filesystem operation"),
            })
        }).await?
    }
}

use registry::{Capability, Flow, FnHandler, NodeContext, NodeDescriptor, NodeFuture};

fn run_file(ctx: NodeContext<'_>) -> NodeFuture<'_> {
    Box::pin(async move {
        ctx.engine
            .execute_file(ctx.workflow, ctx.node, ctx.env, ctx.options)
            .await
            // Only interrupted or timed-out I/O is worth retrying.
            .map_err(|e| {
                let transient = e.chain().any(|c| {
                    c.downcast_ref::<std::io::Error>().is_some_and(|io| {
                        matches!(
                            io.kind(),
                            std::io::ErrorKind::Interrupted
                                | std::io::ErrorKind::TimedOut
                                | std::io::ErrorKind::WouldBlock
                        )
                    })
                });
                if transient {
                    e
                } else {
                    registry::make_permanent(e)
                }
            })
    })
}
static FILE: FnHandler = FnHandler(run_file);

fn file_parameters(extra: Value) -> Value {
    let mut properties = json!({
        "folder": {"title": "Folder alias", "type": "string", "minLength": 1, "maxLength": 64},
        "path": {"title": "Path", "type": "string", "minLength": 1}
    });
    if let (Some(p), Some(e)) = (properties.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    json!({"type": "object", "properties": properties})
}
const READ: &[Capability] = &[Capability::Folder { write: false }];
const WRITE: &[Capability] = &[Capability::Folder { write: true }];
const OUT: &[&str] = &["out"];

/// Scoped filesystem nodes. Every operation needs a folder grant.
pub(crate) const NODES: &[NodeDescriptor] = &[
    NodeDescriptor {
        kind: "file.read",
        version: 1,
        title: "Read text file",
        category: "Files",
        description: "Reads a UTF-8 text file (at most 1 MiB) from a granted folder.",
        ports: OUT,
        capabilities: READ,
        pauses_for_approval: false,
        flow: Flow::Plain,
        parameters: || file_parameters(json!({})),
        output: || json!({"type": "object", "properties": {"path": {"type": "string"}, "text": {"type": "string"}}}),
        handler: &FILE,
    },
    NodeDescriptor {
        kind: "file.create",
        version: 1,
        title: "Create text file",
        category: "Files",
        description:
            "Creates a new text file in a granted folder; existing files are never overwritten.",
        ports: OUT,
        capabilities: WRITE,
        pauses_for_approval: false,
        flow: Flow::Plain,
        parameters: || file_parameters(json!({"text": {"title": "Text", "type": "string"}})),
        output: || json!({"type": "object", "properties": {"path": {"type": "string"}, "bytes": {"type": "integer"}, "created": {"type": "boolean"}}}),
        handler: &FILE,
    },
    NodeDescriptor {
        kind: "file.list",
        version: 1,
        title: "List folder",
        category: "Files",
        description: "Lists up to 1,000 entries of a directory in a granted folder.",
        ports: OUT,
        capabilities: READ,
        pauses_for_approval: false,
        flow: Flow::Plain,
        parameters: || file_parameters(json!({})),
        output: || json!({"type": "object", "properties": {"path": {"type": "string"}, "entries": {"type": "array"}}}),
        handler: &FILE,
    },
    NodeDescriptor {
        kind: "file.mkdir",
        version: 1,
        title: "Create folder",
        category: "Files",
        description: "Creates a directory (and its parents) in a granted folder.",
        ports: OUT,
        capabilities: WRITE,
        pauses_for_approval: false,
        flow: Flow::Plain,
        parameters: || file_parameters(json!({})),
        output: || json!({"type": "object", "properties": {"path": {"type": "string"}, "created": {"type": "boolean"}}}),
        handler: &FILE,
    },
];
