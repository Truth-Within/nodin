//! The portable workflow format (ADR-017).
//!
//! An export is an envelope:
//!
//! ```json
//! {"format": "nodin-workflow", "formatVersion": 1,
//!  "workflow": { ... },
//!  "requires": {"nodeTypes": ["data.set@1"], "plugins": [{"id": "...", "version": "..."}]},
//!  "credentials": [{"alias": "my-api", "type": "bearer", "usedBy": ["node-id"]}]}
//! ```
//!
//! It never contains secret values, grants, folder paths or run history.
//! Credentials appear only as **references**: the alias a node names in its
//! `credential` parameter. Import maps each alias to a local credential of the
//! same id or reports it as missing; every grant must be given again after
//! import. Bare workflow JSON (the format before envelopes) is still accepted.
use super::*;

pub const FORMAT: &str = "nodin-workflow";
pub const FORMAT_VERSION: u64 = 1;

/// Credential references of a workflow: alias → node ids that use it.
fn credential_references(workflow: &Workflow) -> BTreeMap<String, Vec<String>> {
    let mut refs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for node in &workflow.nodes {
        if let Some(alias) = node.parameters["credential"].as_str() {
            refs.entry(alias.to_owned())
                .or_default()
                .push(node.id.clone());
        }
    }
    refs
}

impl Engine {
    /// Export a saved workflow as a portable envelope.
    pub fn export_workflow(&self, id: &str) -> Result<Value> {
        let workflow = self.workflow(id)?;
        let installed: BTreeMap<String, Value> = self
            .plugins()?
            .into_iter()
            .map(|p| (p["id"].as_str().unwrap_or_default().to_owned(), p))
            .collect();
        let mut node_types = BTreeSet::new();
        let mut plugins = BTreeMap::new();
        for node in &workflow.nodes {
            if let Some(pid) = node.kind.strip_prefix("plugin.") {
                let version = installed
                    .get(pid)
                    .map(|p| p["version"].clone())
                    .unwrap_or(Value::Null);
                plugins.insert(pid.to_owned(), json!({"id": pid, "version": version}));
            } else {
                node_types.insert(registry::resolve(&node.kind)?.type_id());
            }
        }
        let credentials: Vec<Value> = credential_references(&workflow)
            .into_iter()
            .map(|(alias, used_by)| json!({"alias": alias, "type": "bearer", "usedBy": used_by}))
            .collect();
        Ok(json!({
            "format": FORMAT,
            "formatVersion": FORMAT_VERSION,
            "workflow": workflow,
            "requires": {
                "nodeTypes": node_types,
                "plugins": plugins.into_values().collect::<Vec<_>>(),
            },
            "credentials": credentials,
        }))
    }

    /// Import an envelope or bare workflow JSON. Saves the workflow (which
    /// validates it) and reports what is missing locally. Imports never grant
    /// access.
    pub fn import_workflow(&self, value: &Value) -> Result<Value> {
        let workflow: Workflow = if value.get("format").is_some() {
            if value["format"] != FORMAT {
                bail!("Not a nodin workflow export")
            }
            let version = value["formatVersion"]
                .as_u64()
                .context("Missing export format version")?;
            if version > FORMAT_VERSION {
                bail!(
                    "This export uses format version {version}, newer than this nodin supports ({FORMAT_VERSION}). Install a newer nodin release to import it"
                )
            }
            serde_json::from_value(value["workflow"].clone())
                .context("Invalid workflow in export")?
        } else {
            serde_json::from_value(value.clone())?
        };
        let local: BTreeSet<String> = self
            .credentials()?
            .into_iter()
            .filter_map(|c| c["id"].as_str().map(str::to_owned))
            .collect();
        let installed: BTreeSet<String> = self
            .plugins()?
            .into_iter()
            .filter_map(|p| p["id"].as_str().map(str::to_owned))
            .collect();
        let missing_plugins: Vec<String> = workflow
            .nodes
            .iter()
            .filter_map(|n| n.kind.strip_prefix("plugin."))
            .filter(|id| !installed.contains(*id))
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if !missing_plugins.is_empty() {
            bail!(
                "Install these plugins before importing: {}",
                missing_plugins.join(", ")
            )
        }
        let saved = self.save(&workflow)?;
        let credentials: Vec<Value> = credential_references(&workflow)
            .into_keys()
            .map(|alias| {
                let found = local.contains(&alias);
                json!({"alias": alias, "mapped": found.then_some(alias.clone()), "missing": !found})
            })
            .collect();
        Ok(json!({
            "id": saved["id"],
            "version": saved["version"],
            "credentials": credentials,
            "grants": "none: review the workflow, then grant folders, origins and credentials explicitly",
        }))
    }
}
