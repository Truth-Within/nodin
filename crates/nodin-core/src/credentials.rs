use super::*;
use zeroize::Zeroizing;

pub(crate) fn valid_id(id: &str) -> Result<()> {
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
        crate::logging::remember_secret(&secret);
        tracing::info!(target: "nodin::credentials", credential = %id, replace, "credential stored");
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
                let revoked = tx.execute("DELETE FROM grants WHERE family='credential' AND alias=?", [&id])?;
                grants::audit(&tx, &engine.actor, if existing.is_some() {"credential.replaced"} else {"credential.created"}, None, Some(&id), json!({"grantsRevoked": revoked}))?;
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
            let revoked = tx.execute(
                "DELETE FROM grants WHERE family='credential' AND alias=?",
                [&id],
            )?;
            tx.execute("DELETE FROM credentials WHERE id=?", [&id])?;
            grants::audit(
                &tx,
                &engine.actor,
                "credential.deleted",
                None,
                Some(&id),
                json!({"grantsRevoked": revoked}),
            )?;
            tx.commit()?;
            Ok(json!({"id":id,"deleted":true}))
        })
        .await?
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
        engine
            .usable_grant(&workflow, "credential", &id, "Credential")?
            .context(
                "Credential access denied; grant this credential to the saved workflow explicitly",
            )?;
        tokio::task::spawn_blocking(move || {
            let db = engine.db.lock().unwrap();
            let key: String = db
                .query_row("SELECT store_key FROM credentials WHERE id=?", [&id], |r| {
                    r.get(0)
                })
                .context("Credential access denied; the credential no longer exists")?;
            let secret = Zeroizing::new(entry(&db, &key)?.get_password().map_err(store_error)?);
            crate::logging::remember_secret(&secret);
            tracing::info!(target: "nodin::credentials", credential = %id, workflow = %workflow.id, "credential used");
            Ok(secret)
        })
        .await?
    }
}
use rusqlite::OptionalExtension;
