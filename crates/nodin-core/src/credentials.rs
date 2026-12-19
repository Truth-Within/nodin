use super::*;
use zeroize::Zeroizing;

fn valid_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 80
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        bail!("Credential id must contain 1–80 ASCII letters, digits, dots, underscores or hyphens")
    }
    Ok(())
}
fn store_error(_: keyring::Error) -> anyhow::Error {
    anyhow::anyhow!("Native credential store unavailable or access denied; unlock your operating-system credential store")
}
fn entry(db: &Connection, key: &str) -> Result<keyring::Entry> {
    if !cfg!(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "windows"
    )) {
        bail!("Native credential storage is unsupported on this platform")
    }
    let profile: String = db.query_row(
        "SELECT value FROM local_settings WHERE key='credential_profile'",
        [],
        |r| r.get(0),
    )?;
    keyring::Entry::new(&format!("nodin.{profile}"), key).map_err(store_error)
}
impl Engine {
    pub fn credentials(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut q = db.prepare("SELECT id FROM credentials ORDER BY id")?;
        let rows = q.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|row| Ok(json!({"id": row?, "storage":"native", "type":"bearer"})))
            .collect()
    }
    pub async fn set_credential(
        &self,
        id: &str,
        secret: Zeroizing<String>,
        replace: bool,
    ) -> Result<Value> {
        valid_id(id)?;
        // Restrict bearer tokens to visible ASCII so header conversion cannot leak invalid values.
        if secret.is_empty()
            || secret.len() > 4096
            || !secret.bytes().all(|c| (33..=126).contains(&c))
        {
            bail!("Bearer token must contain 1–4096 visible ASCII characters")
        }
        let engine = self.clone();
        let id = id.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut db = engine.db.lock().unwrap();
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let existing: Option<String> = tx
                .query_row("SELECT store_key FROM credentials WHERE id=?", [&id], |r| {
                    r.get(0)
                })
                .optional()?;
            if existing.is_some() && !replace {
                bail!("Credential exists; replacement requires explicit approval")
            }
            // Write a fresh store entry first. Never mutate the secret addressed by an
            // existing grant before its replacement and grant revocation commit together.
            let key = uuid::Uuid::new_v4().to_string();
            let item = entry(&tx, &key)?;
            let old_item = existing.as_ref().map(|key| entry(&tx,key)).transpose()?;
            item.set_password(&secret).map_err(store_error)?;
            let persisted = (|| -> Result<()> {
                tx.execute("INSERT OR REPLACE INTO credentials VALUES(?,?)",params![id,key])?;
                tx.execute("DELETE FROM credential_grants WHERE credential=?", [&id])?;
                tx.commit()?;
                Ok(())
            })();
            if let Err(error) = persisted {
                let _ = item.delete_credential();
                return Err(error);
            }
            let old_entry_removed = old_item.is_none_or(|old| matches!(old.delete_credential(),Ok(()) | Err(keyring::Error::NoEntry)));
            Ok(json!({"id":id,"stored":true,"storage":"native","oldEntryRemoved":old_entry_removed}))
        })
        .await?
    }
    pub async fn delete_credential(&self, id: &str) -> Result<Value> {
        valid_id(id)?;
        let engine = self.clone();
        let id = id.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut db = engine.db.lock().unwrap();
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let key: String = tx
                .query_row("SELECT store_key FROM credentials WHERE id=?", [&id], |r| {
                    r.get(0)
                })
                .context("Credential not found")?;
            match entry(&tx, &key)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => (),
                Err(e) => return Err(store_error(e)),
            }
            tx.execute("DELETE FROM credential_grants WHERE credential=?", [&id])?;
            tx.execute("DELETE FROM credentials WHERE id=?", [&id])?;
            tx.commit()?;
            Ok(json!({"id":id,"deleted":true}))
        })
        .await?
    }
    pub fn grant_credential(&self, workflow: &str, credential: &str) -> Result<Value> {
        valid_id(credential)?;
        let w = self.expand_plugins(&self.workflow(workflow)?)?;
        validate(&w)?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let exists: i64 = tx.query_row(
            "SELECT COUNT(*) FROM credentials WHERE id=?",
            [credential],
            |r| r.get(0),
        )?;
        if exists != 1 {
            bail!("Credential not found")
        }
        tx.execute(
            "INSERT OR REPLACE INTO credential_grants VALUES(?,?,?)",
            params![workflow, credential, serde_json::to_string(&w)?],
        )?;
        tx.commit()?;
        Ok(json!({"workflow":workflow,"credential":credential,"granted":true}))
    }
    pub fn revoke_credential(&self, workflow: &str, credential: &str) -> Result<Value> {
        self.db.lock().unwrap().execute(
            "DELETE FROM credential_grants WHERE workflow=? AND credential=?",
            params![workflow, credential],
        )?;
        Ok(json!({"workflow":workflow,"credential":credential,"revoked":true}))
    }
    pub fn credential_grants(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut q = db.prepare(
            "SELECT workflow,credential FROM credential_grants ORDER BY workflow,credential",
        )?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        rows.map(|row| {
            let (workflow, credential) = row?;
            Ok(json!({"workflow":workflow,"credential":credential}))
        })
        .collect()
    }
    pub(crate) async fn credential_for(
        &self,
        workflow: &Workflow,
        id: &str,
    ) -> Result<Zeroizing<String>> {
        valid_id(id)?;
        let engine = self.clone();
        let id = id.to_owned();
        let workflow = workflow.clone();
        tokio::task::spawn_blocking(move || {
            let db = engine.db.lock().unwrap();
            let (definition,key): (String,String) = db.query_row("SELECT g.definition,c.store_key FROM credential_grants g JOIN credentials c ON c.id=g.credential WHERE g.workflow=? AND g.credential=?", params![workflow.id,id], |r| Ok((r.get(0)?,r.get(1)?))).context("Credential access denied; grant this credential to the saved workflow explicitly")?;
            if definition != serde_json::to_string(&workflow)? { bail!("Credential grant is stale; review the changed workflow") }
            Ok(Zeroizing::new(entry(&db,&key)?.get_password().map_err(store_error)?))
        }).await?
    }
}
use rusqlite::OptionalExtension;
