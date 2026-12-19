//! Capability-bound grants (ADR-005) and the append-only audit log.
//!
//! A grant authorizes one capability with a fixed scope for one workflow:
//!
//! | family       | capability            | alias                 | scope                    |
//! |--------------|-----------------------|-----------------------|--------------------------|
//! | `fs`         | `fs.read`, `fs.write` | folder alias          | `{root}`                 |
//! | `net`        | `net.http`            | the origin            | `{origin, methods}`      |
//! | `credential` | `credential.use`      | the credential id     | `{credential}`           |
//!
//! A workflow may hold any number of grants. Each grant stores the *capability
//! uses* it was approved for (the access-relevant fields of the nodes it covers)
//! and a SHA-256 fingerprint of them. Presentation fields such as node position,
//! names, notes, retry policy and request bodies are not part of a use, so
//! editing them never invalidates a grant. At run time the engine recomputes the
//! uses from the executing workflow snapshot and refuses the grant unless the
//! fingerprint matches; the scope is then still enforced on every access.
//!
//! Scopes are never widened by an edit or a migration: widening always requires
//! a new explicit grant.
use super::*;
use sha2::{Digest, Sha256};

pub(crate) const DEFAULT_ALIAS: &str = "default";
const FINGERPRINT_DOMAIN: &[u8] = b"nodin-capability-grant-v1\n";

#[derive(Clone, Debug)]
pub(crate) struct Grant {
    pub id: String,
    pub workflow: String,
    pub family: String,
    pub capability: String,
    pub alias: String,
    pub scope: Value,
    pub uses: Vec<Value>,
    pub fingerprint: String,
    pub state: String,
    pub created: f64,
    pub created_by: String,
}
impl Grant {
    fn public(&self) -> Value {
        json!({
            "id": self.id,
            "workflow": self.workflow,
            "capability": self.capability,
            "alias": self.alias,
            "scope": self.scope,
            "state": self.state,
            "uses": self.uses.len(),
            "fingerprint": self.fingerprint,
            "created": self.created,
            "createdBy": self.created_by,
        })
    }
}

pub(crate) fn valid_alias(alias: &str) -> Result<()> {
    if alias.is_empty()
        || alias.len() > 64
        || !alias
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        bail!("Folder alias must contain 1–64 ASCII letters, digits, dots, underscores or hyphens")
    }
    Ok(())
}

/// Deterministic JSON: object keys sorted at every level.
fn canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            out.push('{');
            let mut keys: Vec<_> = map.keys().collect();
            keys.sort();
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                canonical(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}
fn canonical_string(value: &Value) -> String {
    let mut out = String::new();
    canonical(value, &mut out);
    out
}
fn canonical_set(uses: &[Value]) -> BTreeSet<String> {
    uses.iter().map(canonical_string).collect()
}

/// SHA-256 over the sorted canonical encodings of the capability uses.
pub(crate) fn fingerprint(uses: &[Value]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(FINGERPRINT_DOMAIN);
    for item in canonical_set(uses) {
        hasher.update(item.as_bytes());
        hasher.update(b"\n");
    }
    format!("{:x}", hasher.finalize())
}

/// The folder alias a file node uses (`default` when the node names none).
pub(crate) fn node_folder(node: &Node) -> &str {
    node.parameters["folder"].as_str().unwrap_or(DEFAULT_ALIAS)
}

/// The origin of a literal URL parameter, or `None` when the URL is computed at
/// run time (an expression) or is not a valid HTTP URL.
pub(crate) fn literal_origin(url: &Value) -> Option<String> {
    let text = url.as_str()?;
    if text.contains("{{") {
        return None;
    }
    let parsed = reqwest::Url::parse(text).ok()?;
    if !["http", "https"].contains(&parsed.scheme()) || parsed.host_str().is_none() {
        return None;
    }
    Some(parsed.origin().ascii_serialization())
}

fn kind_at_version(node: &Node) -> String {
    format!("{}@1", node.kind)
}

fn file_uses(workflow: &Workflow, alias: &str) -> Vec<Value> {
    workflow
        .nodes
        .iter()
        .filter(|n| n.kind.starts_with("file.") && node_folder(n) == alias)
        .map(|n| {
            json!({
                "type": kind_at_version(n),
                "node": n.id,
                "folder": alias,
                "path": n.parameters["path"],
                "write": matches!(n.kind.as_str(), "file.create" | "file.mkdir"),
            })
        })
        .collect()
}

fn http_use(node: &Node) -> Value {
    json!({
        "type": kind_at_version(node),
        "node": node.id,
        "method": node.parameters.get("method").cloned().unwrap_or(json!("GET")),
        "url": node.parameters["url"],
        "credential": node.parameters["credential"],
    })
}

/// HTTP nodes with a literal URL belong to the grant for that origin. Nodes whose
/// URL is computed at run time could reach any granted origin, so they belong to
/// every HTTP grant of the workflow.
fn http_uses(workflow: &Workflow, origin: &str) -> Vec<Value> {
    workflow
        .nodes
        .iter()
        .filter(|n| n.kind == "http.request")
        .filter(|n| match literal_origin(&n.parameters["url"]) {
            Some(o) => o == origin,
            None => true,
        })
        .map(http_use)
        .collect()
}

fn credential_uses(workflow: &Workflow, credential: &str) -> Vec<Value> {
    workflow
        .nodes
        .iter()
        .filter(|n| {
            n.kind == "http.request" && n.parameters["credential"].as_str() == Some(credential)
        })
        .map(http_use)
        .collect()
}

/// Capability uses covered by a grant of `family` with `alias` and `scope`.
pub(crate) fn uses_for(
    workflow: &Workflow,
    family: &str,
    alias: &str,
    scope: &Value,
) -> Vec<Value> {
    match family {
        "fs" => file_uses(workflow, alias),
        "net" => http_uses(workflow, scope["origin"].as_str().unwrap_or_default()),
        "credential" => credential_uses(workflow, alias),
        _ => Vec::new(),
    }
}

/// Append one audit event. Call inside the transaction that makes the change.
pub(crate) fn audit(
    db: &Connection,
    actor: &str,
    action: &str,
    workflow: Option<&str>,
    subject: Option<&str>,
    detail: Value,
) -> Result<()> {
    db.execute(
        "INSERT INTO audit_events(at,actor,action,workflow_id,subject,detail) VALUES(?,?,?,?,?,?)",
        params![now(), actor, action, workflow, subject, detail.to_string()],
    )?;
    Ok(())
}

const GRANT_COLUMNS: &str =
    "id,workflow_id,family,capability,alias,scope,uses,fingerprint,state,created,created_by";
fn grant_row(r: &rusqlite::Row) -> rusqlite::Result<(Grant, String, String)> {
    Ok((
        Grant {
            id: r.get(0)?,
            workflow: r.get(1)?,
            family: r.get(2)?,
            capability: r.get(3)?,
            alias: r.get(4)?,
            scope: Value::Null,
            uses: Vec::new(),
            fingerprint: r.get(7)?,
            state: r.get(8)?,
            created: r.get(9)?,
            created_by: r.get(10)?,
        },
        r.get(5)?,
        r.get(6)?,
    ))
}
pub(crate) fn query_grants(
    db: &Connection,
    filter: &str,
    args: &[&dyn rusqlite::ToSql],
) -> Result<Vec<Grant>> {
    let sql = format!("SELECT {GRANT_COLUMNS} FROM grants {filter}");
    let mut query = db.prepare(&sql)?;
    let rows = query.query_map(args, grant_row)?;
    rows.map(|row| {
        let (mut grant, scope, uses) = row?;
        grant.scope = serde_json::from_str(&scope)?;
        grant.uses = serde_json::from_str(&uses)?;
        Ok(grant)
    })
    .collect()
}

/// Re-check every grant of a workflow after it was saved (inside the save
/// transaction). Identical uses keep or restore validity; a strict subset
/// narrows the grant automatically; anything else invalidates it.
pub(crate) fn reconcile(db: &Connection, actor: &str, expanded: &Workflow) -> Result<()> {
    for grant in query_grants(db, "WHERE workflow_id=?", &[&expanded.id])? {
        let uses = uses_for(expanded, &grant.family, &grant.alias, &grant.scope);
        let print = fingerprint(&uses);
        if print == grant.fingerprint {
            if grant.state != "valid" {
                db.execute("UPDATE grants SET state='valid' WHERE id=?", [&grant.id])?;
                audit(
                    db,
                    actor,
                    "grant.revalidated",
                    Some(&grant.workflow),
                    Some(&grant.id),
                    json!({"alias": grant.alias}),
                )?;
            }
            continue;
        }
        let approved = canonical_set(&grant.uses);
        let current = canonical_set(&uses);
        if current.is_subset(&approved) {
            db.execute(
                "UPDATE grants SET uses=?,fingerprint=?,state='valid' WHERE id=?",
                params![serde_json::to_string(&uses)?, print, grant.id],
            )?;
            audit(
                db,
                actor,
                "grant.narrowed",
                Some(&grant.workflow),
                Some(&grant.id),
                json!({"alias": grant.alias, "removedUses": approved.len() - current.len()}),
            )?;
        } else if grant.state == "valid" {
            db.execute("UPDATE grants SET state='invalid' WHERE id=?", [&grant.id])?;
            audit(
                db,
                actor,
                "grant.invalidated",
                Some(&grant.workflow),
                Some(&grant.id),
                json!({"alias": grant.alias, "newUses": current.difference(&approved).count()}),
            )?;
        }
    }
    Ok(())
}

impl Engine {
    fn put_grant(
        &self,
        workflow_id: &str,
        family: &str,
        capability: &str,
        alias: &str,
        scope: Value,
    ) -> Result<Value> {
        let workflow = self.expand_plugins(&self.workflow(workflow_id)?)?;
        validate(&workflow)?;
        let uses = uses_for(&workflow, family, alias, &scope);
        let print = fingerprint(&uses);
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if family == "credential" {
            let exists: i64 = tx.query_row(
                "SELECT COUNT(*) FROM credentials WHERE id=?",
                [alias],
                |r| r.get(0),
            )?;
            if exists != 1 {
                bail!("Credential not found")
            }
        }
        let replaced = tx.execute(
            "DELETE FROM grants WHERE workflow_id=? AND family=? AND alias=?",
            params![workflow_id, family, alias],
        )? > 0;
        let id = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO grants VALUES(?,?,?,?,?,?,?,?,'valid',?,?)",
            params![
                id,
                workflow_id,
                family,
                capability,
                alias,
                scope.to_string(),
                serde_json::to_string(&uses)?,
                print,
                now(),
                &*self.actor
            ],
        )?;
        audit(
            &tx,
            &self.actor,
            if replaced {
                "grant.replaced"
            } else {
                "grant.created"
            },
            Some(workflow_id),
            Some(&id),
            json!({"capability": capability, "alias": alias, "scope": scope, "uses": uses.len()}),
        )?;
        tx.commit()?;
        Ok(json!({
            "id": id,
            "workflow": workflow_id,
            "capability": capability,
            "alias": alias,
            "scope": scope,
            "uses": uses.len(),
            "state": "valid",
            "replaced": replaced,
            "boundToCapabilities": true,
        }))
    }

    /// Grant a folder under an alias. File nodes select it with `folder: <alias>`
    /// (nodes without `folder` use the alias `default`). Write access must be
    /// requested explicitly.
    pub fn grant_folder(
        &self,
        workflow: &str,
        alias: &str,
        root: &Path,
        writable: bool,
    ) -> Result<Value> {
        valid_alias(alias)?;
        let root = root.canonicalize().context("Grant root must exist")?;
        let _directory = cap_std::fs::Dir::open_ambient_dir(&root, cap_std::ambient_authority())
            .context("Grant root must be an accessible directory")?;
        let root = root
            .to_str()
            .context("Grant root must be UTF-8")?
            .to_owned();
        let capability = if writable { "fs.write" } else { "fs.read" };
        let mut result =
            self.put_grant(workflow, "fs", capability, alias, json!({"root": root}))?;
        result["root"] = json!(root);
        result["writable"] = json!(writable);
        Ok(result)
    }
    /// Grant the default folder alias (compatibility with single-folder workflows).
    pub fn grant_files(&self, workflow: &str, root: &Path, writable: bool) -> Result<Value> {
        self.grant_folder(workflow, DEFAULT_ALIAS, root, writable)
    }
    pub fn grant_http(&self, workflow: &str, origin: &str, methods: &[String]) -> Result<Value> {
        let url = http::parsed_url(origin)?;
        if url.path() != "/" || url.query().is_some() {
            bail!("Grant requires an origin only: scheme://host[:port]")
        }
        if methods.is_empty()
            || methods.iter().any(|method| {
                !["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"]
                    .contains(&method.as_str())
            })
        {
            bail!("Specify explicit supported uppercase HTTP methods")
        }
        let mut methods = methods.to_vec();
        methods.sort();
        methods.dedup();
        let origin = url.origin().ascii_serialization();
        let mut result = self.put_grant(
            workflow,
            "net",
            "net.http",
            &origin,
            json!({"origin": origin, "methods": methods}),
        )?;
        result["origin"] = json!(origin);
        result["methods"] = json!(methods);
        Ok(result)
    }
    pub fn grant_credential(&self, workflow: &str, credential: &str) -> Result<Value> {
        credentials::valid_id(credential)?;
        let mut result = self.put_grant(
            workflow,
            "credential",
            "credential.use",
            credential,
            json!({"credential": credential}),
        )?;
        result["credential"] = json!(credential);
        result["granted"] = json!(true);
        Ok(result)
    }

    fn revoke_where(&self, filter: &str, args: &[&dyn rusqlite::ToSql]) -> Result<usize> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let victims = query_grants(&tx, filter, args)?;
        for grant in &victims {
            tx.execute("DELETE FROM grants WHERE id=?", [&grant.id])?;
            audit(
                &tx,
                &self.actor,
                "grant.revoked",
                Some(&grant.workflow),
                Some(&grant.id),
                json!({"capability": grant.capability, "alias": grant.alias, "scope": grant.scope}),
            )?;
        }
        tx.commit()?;
        Ok(victims.len())
    }
    /// Revoke one grant by id.
    pub fn revoke_grant(&self, id: &str) -> Result<Value> {
        let count = self.revoke_where("WHERE id=?", &[&id])?;
        if count == 0 {
            bail!("Grant not found")
        }
        Ok(json!({"id": id, "revoked": true}))
    }
    /// Revoke folder grants of a workflow: one alias, or all when `alias` is `None`.
    pub fn revoke_folder(&self, workflow: &str, alias: Option<&str>) -> Result<Value> {
        let count = match alias {
            Some(alias) => self.revoke_where(
                "WHERE workflow_id=? AND family='fs' AND alias=?",
                &[&workflow, &alias],
            )?,
            None => self.revoke_where("WHERE workflow_id=? AND family='fs'", &[&workflow])?,
        };
        Ok(json!({"workflow": workflow, "revoked": count > 0, "count": count}))
    }
    pub fn revoke_files(&self, workflow: &str) -> Result<Value> {
        self.revoke_folder(workflow, None)
    }
    /// Revoke HTTP grants of a workflow: one origin, or all when `origin` is `None`.
    pub fn revoke_http_origin(&self, workflow: &str, origin: Option<&str>) -> Result<Value> {
        let count = match origin {
            Some(origin) => {
                let origin = http::parsed_url(origin)?.origin().ascii_serialization();
                self.revoke_where(
                    "WHERE workflow_id=? AND family='net' AND alias=?",
                    &[&workflow, &origin],
                )?
            }
            None => self.revoke_where("WHERE workflow_id=? AND family='net'", &[&workflow])?,
        };
        Ok(json!({"workflow": workflow, "revoked": count > 0, "count": count}))
    }
    pub fn revoke_http(&self, workflow: &str) -> Result<Value> {
        self.revoke_http_origin(workflow, None)
    }
    pub fn revoke_credential(&self, workflow: &str, credential: &str) -> Result<Value> {
        self.revoke_where(
            "WHERE workflow_id=? AND family='credential' AND alias=?",
            &[&workflow, &credential],
        )?;
        Ok(json!({"workflow": workflow, "credential": credential, "revoked": true}))
    }

    /// Every grant, optionally for one workflow, ordered by workflow, capability and alias.
    pub fn grants(&self, workflow: Option<&str>) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let rows = match workflow {
            Some(w) => query_grants(
                &db,
                "WHERE workflow_id=? ORDER BY workflow_id,capability,alias",
                &[&w],
            )?,
            None => query_grants(&db, "ORDER BY workflow_id,capability,alias", &[])?,
        };
        Ok(rows.iter().map(Grant::public).collect())
    }
    pub fn file_grants(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        Ok(query_grants(&db, "WHERE family='fs' ORDER BY workflow_id,alias", &[])?
            .into_iter()
            .map(|g| {
                json!({"id": g.id, "workflow": g.workflow, "alias": g.alias, "root": g.scope["root"],
                       "writable": g.capability == "fs.write", "state": g.state})
            })
            .collect())
    }
    pub fn http_grants(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        Ok(
            query_grants(&db, "WHERE family='net' ORDER BY workflow_id,alias", &[])?
                .into_iter()
                .map(|g| {
                    json!({"id": g.id, "workflow": g.workflow, "origin": g.scope["origin"],
                       "methods": g.scope["methods"], "state": g.state})
                })
                .collect(),
        )
    }
    pub fn credential_grants(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        Ok(query_grants(&db, "WHERE family='credential' ORDER BY workflow_id,alias", &[])?
            .into_iter()
            .map(|g| json!({"id": g.id, "workflow": g.workflow, "credential": g.alias, "state": g.state}))
            .collect())
    }

    /// Newest audit events first.
    pub fn audit_events(&self, workflow: Option<&str>, limit: usize) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let limit = limit.clamp(1, 10_000) as i64;
        let mut query = db.prepare(
            "SELECT seq,at,actor,action,workflow_id,subject,detail FROM audit_events
             WHERE (?1 IS NULL OR workflow_id=?1) ORDER BY seq DESC LIMIT ?2",
        )?;
        let rows = query.query_map(params![workflow, limit], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, f64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?;
        rows.map(|row| {
            let (seq, at, actor, action, workflow, subject, detail) = row?;
            Ok(
                json!({"seq": seq, "at": at, "actor": actor, "action": action, "workflow": workflow,
                      "subject": subject, "detail": serde_json::from_str::<Value>(&detail)?}),
            )
        })
        .collect()
    }

    /// The grant of `family`/`alias` for the executing workflow, if its
    /// fingerprint matches the uses in that workflow. Errors name the reason.
    pub(crate) fn usable_grant(
        &self,
        workflow: &Workflow,
        family: &str,
        alias: &str,
        label: &str,
    ) -> Result<Option<Grant>> {
        let found = {
            let db = self.db.lock().unwrap();
            query_grants(
                &db,
                "WHERE workflow_id=? AND family=? AND alias=?",
                &[&workflow.id, &family, &alias],
            )?
        };
        let Some(grant) = found.into_iter().next() else {
            return Ok(None);
        };
        self.ensure_current(workflow, &grant, label)?;
        Ok(Some(grant))
    }
    pub(crate) fn workflow_grants(&self, workflow: &Workflow, family: &str) -> Result<Vec<Grant>> {
        let db = self.db.lock().unwrap();
        query_grants(
            &db,
            "WHERE workflow_id=? AND family=?",
            &[&workflow.id, &family],
        )
    }
    /// Refuse a grant whose approved uses differ from the executing snapshot.
    pub(crate) fn ensure_current(
        &self,
        workflow: &Workflow,
        grant: &Grant,
        label: &str,
    ) -> Result<()> {
        let uses = uses_for(workflow, &grant.family, &grant.alias, &grant.scope);
        if fingerprint(&uses) != grant.fingerprint {
            bail!(
                "{label} grant is stale: the workflow's access changed; review and grant it again"
            )
        }
        Ok(())
    }
}
