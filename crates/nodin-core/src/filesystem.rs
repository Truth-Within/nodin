//! Explicit grants are separate from portable workflow definitions.
use super::*;
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use std::io::{Read, Write};
const LIMIT: usize = 1024 * 1024;

impl Engine {
    pub fn grant_files(&self, id: &str, root: &Path, writable: bool) -> Result<Value> {
        let workflow = self.expand_plugins(&self.workflow(id)?)?;
        validate(&workflow)?;
        let root = root.canonicalize().context("Grant root must exist")?;
        let _directory = Dir::open_ambient_dir(&root, ambient_authority())
            .context("Grant root must be an accessible directory")?;
        let root = root.to_str().context("Grant root must be UTF-8")?;
        self.db.lock().unwrap().execute(
            "INSERT OR REPLACE INTO file_grants VALUES(?,?,?,?)",
            params![id, serde_json::to_string(&workflow)?, root, writable],
        )?;
        Ok(json!({"workflow":id,"root":root,"writable":writable,"boundToDefinition":true}))
    }
    pub fn revoke_files(&self, id: &str) -> Result<Value> {
        let count = self
            .db
            .lock()
            .unwrap()
            .execute("DELETE FROM file_grants WHERE id=?", [id])?;
        Ok(json!({"workflow":id,"revoked":count>0}))
    }
    pub fn file_grants(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut query = db.prepare("SELECT id,root,writable FROM file_grants ORDER BY id")?;
        let rows = query.query_map([], |r| Ok(json!({"workflow":r.get::<_,String>(0)?,"root":r.get::<_,String>(1)?,"writable":r.get::<_,bool>(2)?})))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
    pub(crate) async fn execute_file(
        &self,
        workflow: &Workflow,
        node: &Node,
        env: &Value,
    ) -> Result<Value> {
        let (definition, root, writable): (String, String, bool) = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT workflow,root,writable FROM file_grants WHERE id=?",
                [&workflow.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .context("Filesystem access denied: grant a folder explicitly")?;
        if definition != serde_json::to_string(workflow)? {
            bail!("Filesystem grant is stale: review and grant the changed workflow again")
        }
        let kind = node.kind.clone();
        if !writable && ["file.create", "file.mkdir"].contains(&kind.as_str()) {
            bail!("Filesystem grant is read-only")
        }
        let parameters = resolve(&node.parameters, env);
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
