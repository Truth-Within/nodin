//! Declarative integrations never load or execute third-party code.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plugin {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub base: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub parameters: BTreeMap<String, Value>,
    #[serde(default)]
    pub permissions: Vec<String>,
    /// Publisher name; required by schema 2 (signed packages).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
}
impl Plugin {
    pub fn validate(&self) -> Result<()> {
        if !(1..=2).contains(&self.schema_version)
            || self.id.is_empty()
            || self.id.len() > 80
            || !self
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            || self.name.trim().is_empty()
            || self.version.trim().is_empty()
            || !["data.identity", "data.set", "data.map"].contains(&self.base.as_str())
            || !self.permissions.is_empty()
        {
            bail!("Invalid declarative plugin: require schema 1 or 2, safe id, name/version, supported data base and no permissions")
        }
        let publisher = self.publisher.as_deref().map(str::trim);
        if self.schema_version == 2 && !publisher.is_some_and(|p| !p.is_empty() && p.len() <= 120) {
            bail!("A schema-2 manifest needs a publisher name (1–120 characters)")
        }
        if serde_json::to_vec(self)?.len() > 256 * 1024 {
            bail!("Plugin manifest exceeds 256 KiB")
        }
        Ok(())
    }
}
impl Engine {
    /// Install an unsigned schema-1 manifest as a "local unsigned data-only"
    /// plugin (DE-3 development mode). Clients call this only after the user
    /// explicitly chose to trust an unsigned manifest: the CLI needs
    /// `--allow-unsigned`, the desktop asks for native confirmation. Schema-2
    /// manifests must come as signed packages.
    pub fn install_unsigned_plugin(&self, plugin: &Plugin, replace: bool) -> Result<Value> {
        plugin.validate()?;
        if plugin.schema_version != 1 {
            bail!("A schema-2 manifest must be installed as a signed package")
        }
        self.store_plugin(plugin, None, None, replace)
    }
    pub(crate) fn store_plugin(
        &self,
        plugin: &Plugin,
        signer: Option<&str>,
        signature: Option<&Value>,
        replace: bool,
    ) -> Result<Value> {
        plugin.validate()?;
        let body = serde_json::to_string(plugin)?;
        let sql = if replace {
            "INSERT INTO plugins(id,body,signer,signature) VALUES(?,?,?,?) ON CONFLICT(id) DO UPDATE SET body=excluded.body, signer=excluded.signer, signature=excluded.signature"
        } else {
            "INSERT INTO plugins(id,body,signer,signature) VALUES(?,?,?,?)"
        };
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        if trust::blocked_plugins(&tx)?.get(&plugin.id) == Some(&trust::REVOKED) {
            bail!("Plugin '{}' is revoked; it cannot be installed", plugin.id)
        }
        tx.execute(
            sql,
            params![plugin.id, body, signer, signature.map(|s| s.to_string())],
        )
        .context("Plugin installation failed; use --replace explicitly to update an existing id")?;
        let trust = if signer.is_some() {
            trust::SIGNED
        } else {
            trust::LOCAL_UNSIGNED
        };
        grants::audit(
            &tx,
            &self.actor,
            "plugin.installed",
            None,
            Some(&plugin.id),
            json!({"version": plugin.version, "replace": replace, "trust": trust, "signer": signer}),
        )?;
        tx.commit()?;
        Ok(
            json!({"id":plugin.id,"version":plugin.version,"type":format!("plugin.{}",plugin.id),"trust":trust}),
        )
    }
    /// Installed plugins: each manifest with its `trust` state
    /// (local-unsigned, signed, revoked or untrusted) and `signer` key id.
    pub fn plugins(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut query = db.prepare("SELECT id,body,signer FROM plugins ORDER BY id")?;
        let rows: Vec<(String, String, Option<String>)> = query
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        rows.into_iter()
            .map(|(id, body, signer)| {
                let mut v: Value = serde_json::from_str(&body)?;
                v["trust"] = json!(trust::status(&db, &id, signer.as_deref())?);
                v["signer"] = json!(signer);
                Ok(v)
            })
            .collect()
    }
    pub fn remove_plugin(&self, id: &str) -> Result<Value> {
        let db = self.db.lock().unwrap();
        let count = db.execute("DELETE FROM plugins WHERE id=?", [id])?;
        if count > 0 {
            grants::audit(
                &db,
                &self.actor,
                "plugin.removed",
                None,
                Some(id),
                json!({}),
            )?;
        }
        Ok(json!({"id":id,"removed":count>0}))
    }
    pub fn integrations(&self) -> Result<Vec<String>> {
        let mut catalog: Vec<String> = types().iter().map(|s| s.to_string()).collect();
        let db = self.db.lock().unwrap();
        let blocked = trust::blocked_plugins(&db)?;
        for id in plugins::catalog(&db)?.keys() {
            if !blocked.contains_key(id) {
                catalog.push(format!("plugin.{id}"));
            }
        }
        Ok(catalog)
    }
    /// Every node type available to workflows: built-in descriptors, then
    /// installed declarative plugins (which inherit their base node's
    /// capabilities and can never add any).
    pub fn node_catalog(&self) -> Result<Vec<Value>> {
        let mut out: Vec<Value> = registry::descriptors().map(|d| d.describe()).collect();
        let statuses: BTreeMap<String, Value> = self
            .plugins()?
            .into_iter()
            .map(|p| {
                (
                    p["id"].as_str().unwrap_or_default().to_owned(),
                    p["trust"].clone(),
                )
            })
            .collect();
        for p in catalog(&self.db.lock().unwrap())?.values() {
            let mut entry = plugin_type(p)?;
            entry["plugin"]["trust"] = statuses.get(&p.id).cloned().unwrap_or(Value::Null);
            out.push(entry);
        }
        Ok(out)
    }
    /// Describe one node type (`kind`, `kind@version` or `plugin.<id>`).
    pub fn node_type(&self, kind: &str) -> Result<Value> {
        if let Some(id) = kind.strip_prefix("plugin.") {
            let catalog = catalog(&self.db.lock().unwrap())?;
            let p = catalog
                .get(id)
                .with_context(|| format!("Plugin '{id}' is not installed"))?;
            return plugin_type(p);
        }
        Ok(registry::resolve(kind)?.describe())
    }
    pub fn validate_workflow(&self, workflow: &Workflow) -> Result<Vec<String>> {
        validate(&self.expand_plugins(workflow)?)
    }
    pub(crate) fn expand_plugins(&self, workflow: &Workflow) -> Result<Workflow> {
        let db = self.db.lock().unwrap();
        trust::ensure_usable(&db, workflow)?;
        let catalog = catalog(&db)?;
        expand_with(&catalog, workflow)
    }
}

/// Installed, validated declarative plugins keyed by id.
pub(crate) fn catalog(db: &Connection) -> Result<BTreeMap<String, Plugin>> {
    let mut query = db.prepare("SELECT body FROM plugins ORDER BY id")?;
    let rows = query.query_map([], |row| row.get::<_, String>(0))?;
    rows.map(|row| {
        let p: Plugin = serde_json::from_str(&row?)?;
        p.validate()?;
        Ok((p.id.clone(), p))
    })
    .collect()
}

/// Replace every `plugin.<id>` node with its declared base node and parameters.
pub(crate) fn expand_with(
    catalog: &BTreeMap<String, Plugin>,
    workflow: &Workflow,
) -> Result<Workflow> {
    let mut result = workflow.clone();
    for node in &mut result.nodes {
        if let Some(id) = node.kind.strip_prefix("plugin.") {
            let p = catalog
                .get(id)
                .with_context(|| format!("Plugin '{id}' is not installed"))?;
            let mut parameters = p.parameters.clone();
            if !node.parameters.is_null() {
                let overrides = node
                    .parameters
                    .as_object()
                    .context("Plugin parameters must be an object")?;
                parameters.extend(overrides.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
            node.parameters = serde_json::to_value(parameters)?;
            node.extra
                .insert("resolvedPlugin".into(), serde_json::to_value(p)?);
            node.kind = p.base.clone();
        }
    }
    Ok(result)
}

/// The catalogue entry of an installed plugin: its base node's description,
/// with the plugin's defaults shown on the parameter schema.
fn plugin_type(p: &Plugin) -> Result<Value> {
    let base = registry::resolve(&p.base)?;
    let mut entry = base.describe();
    let mut schema = (base.parameters)();
    for (key, value) in &p.parameters {
        schema["properties"][key]["default"] = value.clone();
    }
    entry["type"] = json!(format!("plugin.{}", p.id));
    entry["id"] = json!(format!("plugin.{}@1", p.id));
    entry["version"] = json!(1);
    entry["title"] = json!(p.name);
    entry["category"] = json!("Plugins");
    entry["description"] = json!(p.description);
    entry["parameters"] = schema;
    entry["plugin"] = json!({"id": p.id, "version": p.version, "base": base.type_id()});
    Ok(entry)
}
