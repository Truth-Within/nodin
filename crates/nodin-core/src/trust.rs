//! Signed plugin packages, the local trust store and the revocation list
//! (ADR-015).
//!
//! A package is a schema-2 plugin manifest plus an ed25519 signature over
//! `nodin-plugin-v2\n` followed by the SHA-256 (hex) of the manifest's
//! canonical JSON. A package installs only if its key is in the local trust
//! store, which the user fills explicitly, and neither the key nor the plugin
//! is revoked. Schema-1 manifests stay installable as clearly labelled "local
//! unsigned data-only" plugins.
//!
//! Revocation is checked at install, whenever the plugin catalogue is used to
//! expand a workflow, and at run time (including resume): a revoked plugin, or
//! a plugin whose key was revoked or is no longer trusted, cannot start or
//! continue a run. Existing run records stay readable.
use super::*;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};

const DOMAIN: &[u8] = b"nodin-plugin-v2\n";
pub const PACKAGE_FORMAT: &str = "nodin-plugin-package";

/// Trust state of an installed plugin.
pub const LOCAL_UNSIGNED: &str = "local-unsigned";
pub const SIGNED: &str = "signed";
pub const REVOKED: &str = "revoked";
pub const UNTRUSTED: &str = "untrusted";

pub fn key_id(public_key: &VerifyingKey) -> String {
    hex::encode(&Sha256::digest(public_key.as_bytes())[..16])
}

/// SHA-256 (hex) of a manifest's canonical JSON.
pub fn content_hash(manifest: &Value) -> String {
    hex::encode(Sha256::digest(
        grants::canonical_string(manifest).as_bytes(),
    ))
}

fn payload(hash: &str) -> Vec<u8> {
    [DOMAIN, hash.as_bytes()].concat()
}

fn verifying_key(hex_key: &str) -> Result<VerifyingKey> {
    let bytes: [u8; 32] = hex::decode(hex_key.trim())
        .ok()
        .and_then(|b| b.try_into().ok())
        .context("A public key is 32 bytes, hex encoded")?;
    VerifyingKey::from_bytes(&bytes).context("Invalid ed25519 public key")
}

/// A new publisher key pair (for `n3n plugins keygen`). The secret stays in
/// the returned value only; callers write it to a protected file.
pub fn generate_key() -> Value {
    let mut seed = zeroize::Zeroizing::new([0u8; 32]);
    getrandom::fill(seed.as_mut()).expect("operating-system random number generator");
    let key = SigningKey::from_bytes(&seed);
    let public = key.verifying_key();
    json!({
        "algorithm": "ed25519",
        "keyId": key_id(&public),
        "publicKey": hex::encode(public.as_bytes()),
        "secretKey": hex::encode(key.to_bytes()),
    })
}

/// Sign a schema-2 manifest with a key file produced by [`generate_key`].
pub fn sign(manifest: &Plugin, key_file: &Value) -> Result<Value> {
    if manifest.schema_version != 2 {
        bail!("Only schema-2 manifests are signed; set schemaVersion to 2 and a publisher")
    }
    manifest.validate()?;
    let secret = zeroize::Zeroizing::new(
        hex::decode(
            key_file["secretKey"]
                .as_str()
                .context("Key file has no secretKey")?,
        )
        .context("Invalid secretKey")?,
    );
    let bytes: [u8; 32] = secret
        .as_slice()
        .try_into()
        .context("A secret key is 32 bytes")?;
    let key = SigningKey::from_bytes(&bytes);
    let manifest_value = serde_json::to_value(manifest)?;
    let hash = content_hash(&manifest_value);
    let signature = key.sign(&payload(&hash));
    let public = key.verifying_key();
    Ok(json!({
        "format": PACKAGE_FORMAT,
        "formatVersion": 1,
        "manifest": manifest_value,
        "signature": {
            "algorithm": "ed25519",
            "keyId": key_id(&public),
            "publicKey": hex::encode(public.as_bytes()),
            "contentHash": hash,
            "value": hex::encode(signature.to_bytes()),
        }
    }))
}

/// A package whose signature is mathematically valid. Trust is checked
/// separately.
pub struct Verified {
    pub plugin: Plugin,
    pub key_id: String,
    pub signature: Value,
}

pub fn verify(package: &Value) -> Result<Verified> {
    if package["format"] != PACKAGE_FORMAT || package["formatVersion"] != 1 {
        bail!("Not a nodin plugin package (format {PACKAGE_FORMAT}, version 1)")
    }
    let manifest = &package["manifest"];
    let plugin: Plugin =
        serde_json::from_value(manifest.clone()).context("Invalid plugin manifest in package")?;
    if plugin.schema_version != 2 {
        bail!("Signed packages must contain a schema-2 manifest")
    }
    plugin.validate()?;
    let sig = &package["signature"];
    if sig["algorithm"] != "ed25519" {
        bail!("Unsupported signature algorithm")
    }
    let public = verifying_key(sig["publicKey"].as_str().unwrap_or_default())?;
    let id = key_id(&public);
    if sig["keyId"].as_str() != Some(id.as_str()) {
        bail!("Package key id does not match its public key")
    }
    // Hash the manifest as the engine will store it, not as the file spells it.
    let hash = content_hash(&serde_json::to_value(&plugin)?);
    if sig["contentHash"].as_str() != Some(hash.as_str()) {
        bail!("Package content hash does not match its manifest")
    }
    let bytes: [u8; 64] = hex::decode(sig["value"].as_str().unwrap_or_default())
        .ok()
        .and_then(|b| b.try_into().ok())
        .context("Invalid signature encoding")?;
    public
        .verify(&payload(&hash), &Signature::from_bytes(&bytes))
        .context("Package signature is invalid")?;
    Ok(Verified {
        plugin,
        key_id: id,
        signature: sig.clone(),
    })
}

fn is_revoked(db: &Connection, kind: &str, subject: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT COUNT(*) FROM plugin_revocations WHERE kind=? AND subject=?",
        params![kind, subject],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

fn is_trusted(db: &Connection, key: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT COUNT(*) FROM plugin_trust WHERE key_id=?",
        [key],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// Trust state of the installed plugin `id` (signed by `signer`, if any).
pub(crate) fn status(db: &Connection, id: &str, signer: Option<&str>) -> Result<&'static str> {
    if is_revoked(db, "plugin", id)? {
        return Ok(REVOKED);
    }
    match signer {
        None => Ok(LOCAL_UNSIGNED),
        Some(key) if is_revoked(db, "key", key)? => Ok(REVOKED),
        Some(key) if !is_trusted(db, key)? => Ok(UNTRUSTED),
        Some(_) => Ok(SIGNED),
    }
}

/// Plugin ids that must not be used: revoked, or signed by a revoked or no
/// longer trusted key.
pub(crate) fn blocked_plugins(db: &Connection) -> Result<BTreeMap<String, &'static str>> {
    let mut query = db.prepare("SELECT id, signer FROM plugins")?;
    let rows: Vec<(String, Option<String>)> = query
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut blocked = BTreeMap::new();
    for (id, signer) in rows {
        let s = status(db, &id, signer.as_deref())?;
        if s == REVOKED || s == UNTRUSTED {
            blocked.insert(id, s);
        }
    }
    // A revoked id stays blocked even if it is not installed (re-install).
    let mut query = db.prepare("SELECT subject FROM plugin_revocations WHERE kind='plugin'")?;
    for id in query.query_map([], |r| r.get::<_, String>(0))? {
        blocked.insert(id?, REVOKED);
    }
    Ok(blocked)
}

/// Refuse a workflow (or run snapshot) that uses a blocked plugin.
pub(crate) fn ensure_usable(db: &Connection, workflow: &Workflow) -> Result<()> {
    let blocked = blocked_plugins(db)?;
    for node in &workflow.nodes {
        let id = node
            .kind
            .strip_prefix("plugin.")
            .map(str::to_owned)
            .or_else(|| {
                node.extra
                    .get("resolvedPlugin")
                    .and_then(|p| p["id"].as_str())
                    .map(str::to_owned)
            });
        if let Some(id) = id {
            match blocked.get(&id) {
                Some(&REVOKED) => bail!("Plugin '{id}' is revoked and cannot run"),
                Some(_) => bail!(
                    "Plugin '{id}' is signed by a key that is no longer trusted and cannot run"
                ),
                None => {}
            }
        }
    }
    Ok(())
}

impl Engine {
    /// Install a signed package after checking signature, trust and
    /// revocation.
    pub fn install_package(&self, package: &Value, replace: bool) -> Result<Value> {
        let verified = verify(package)?;
        let db = self.db.lock().unwrap();
        if is_revoked(&db, "key", &verified.key_id)? {
            bail!("The package's signing key {} is revoked", verified.key_id)
        }
        if !is_trusted(&db, &verified.key_id)? {
            bail!(
                "The package is signed by key {} ({}), which is not in the trust store. Review the publisher, then trust the key explicitly",
                verified.key_id,
                verified.plugin.publisher.as_deref().unwrap_or("unknown publisher")
            )
        }
        drop(db);
        self.store_plugin(
            &verified.plugin,
            Some(&verified.key_id),
            Some(&verified.signature),
            replace,
        )
    }

    pub fn trust_key(&self, name: &str, public_key: &str) -> Result<Value> {
        let key = verifying_key(public_key)?;
        let id = key_id(&key);
        if name.trim().is_empty() || name.len() > 120 {
            bail!("A trusted key needs a name of 1–120 characters")
        }
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        if is_revoked(&tx, "key", &id)? {
            bail!("Key {id} is revoked; remove the revocation first if this was a mistake")
        }
        tx.execute(
            "INSERT INTO plugin_trust(key_id,public_key,name,added,added_by) VALUES(?,?,?,?,?)",
            params![id, hex::encode(key.as_bytes()), name, now(), &*self.actor],
        )
        .context("This key is already trusted")?;
        grants::audit(
            &tx,
            &self.actor,
            "trust.added",
            None,
            Some(&id),
            json!({"name": name}),
        )?;
        tx.commit()?;
        Ok(json!({"keyId": id, "name": name}))
    }

    pub fn untrust_key(&self, key_id: &str) -> Result<Value> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let removed = tx.execute("DELETE FROM plugin_trust WHERE key_id=?", [key_id])?;
        if removed > 0 {
            grants::audit(
                &tx,
                &self.actor,
                "trust.removed",
                None,
                Some(key_id),
                json!({}),
            )?;
        }
        tx.commit()?;
        Ok(json!({"keyId": key_id, "removed": removed > 0}))
    }

    pub fn trusted_keys(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut q = db.prepare(
            "SELECT key_id,public_key,name,added,added_by FROM plugin_trust ORDER BY added",
        )?;
        let rows = q.query_map([], |r| {
            Ok(json!({
                "keyId": r.get::<_, String>(0)?, "publicKey": r.get::<_, String>(1)?,
                "name": r.get::<_, String>(2)?, "added": r.get::<_, f64>(3)?,
                "addedBy": r.get::<_, String>(4)?,
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Revoke a plugin id (`kind` "plugin") or a signing key (`kind` "key").
    pub fn revoke(&self, kind: &str, subject: &str, reason: &str) -> Result<Value> {
        if !["plugin", "key"].contains(&kind) || subject.is_empty() {
            bail!("Revoke a plugin id or a key id")
        }
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO plugin_revocations(kind,subject,reason,at,actor) VALUES(?,?,?,?,?)",
            params![kind, subject, reason, now(), &*self.actor],
        )?;
        grants::audit(
            &tx,
            &self.actor,
            &format!("{kind}.revoked"),
            None,
            Some(subject),
            json!({"reason": reason}),
        )?;
        tx.commit()?;
        Ok(json!({"kind": kind, "subject": subject, "revoked": true}))
    }

    /// Remove a revocation (an explicit, audited correction).
    pub fn unrevoke(&self, kind: &str, subject: &str) -> Result<Value> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        let removed = tx.execute(
            "DELETE FROM plugin_revocations WHERE kind=? AND subject=?",
            params![kind, subject],
        )?;
        if removed > 0 {
            grants::audit(
                &tx,
                &self.actor,
                &format!("{kind}.unrevoked"),
                None,
                Some(subject),
                json!({}),
            )?;
        }
        tx.commit()?;
        Ok(json!({"kind": kind, "subject": subject, "removed": removed > 0}))
    }

    pub fn revocations(&self) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut q =
            db.prepare("SELECT kind,subject,reason,at,actor FROM plugin_revocations ORDER BY at")?;
        let rows = q.query_map([], |r| {
            Ok(json!({
                "kind": r.get::<_, String>(0)?, "subject": r.get::<_, String>(1)?,
                "reason": r.get::<_, String>(2)?, "at": r.get::<_, f64>(3)?,
                "actor": r.get::<_, String>(4)?,
            }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
