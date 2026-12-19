//! Database reliability (ADR-013; H1): backup and restore, retention,
//! run pinning, content digests and network-filesystem detection.
//!
//! **Backup** (`n3n backup DIR`) writes a consistent copy of the database
//! (`VACUUM INTO`, which reads one snapshot while other connections keep
//! working), copies every referenced blob (verifying its hash) and writes a
//! manifest with the database hash, the blob list, row counts and the
//! credentials that will need re-entry. **Keyring secrets are never
//! included** (L-5): exporting them would weaken their protection.
//!
//! **Restore** (`n3n restore DIR`) only targets an empty or new `NODIN_HOME`.
//! It checks the manifest, the database hash, `integrity_check` and the
//! schema version (a newer schema is refused) before copying anything, then
//! verifies each blob. Credential grants whose secret is not in this
//! machine's credential store are made `invalid` (fail closed, audited);
//! they need the secret re-entered and the grant re-approved.
use super::*;
use sha2::Digest;

const BACKUP_FORMAT: &str = "nodin-backup";
const BACKUP_VERSION: u64 = 1;
/// Statuses a retention sweep may delete; every other run is kept.
pub const PRUNABLE: [&str; 4] = ["succeeded", "failed", "cancelled", "timed_out"];

fn sha256_file(path: &Path) -> Result<String> {
    let mut hasher = sha2::Sha256::new();
    let mut file = File::open(path)?;
    std::io::copy(&mut file, &mut hasher)?;
    Ok(hex::encode(hasher.finalize()))
}

fn integrity(db: &Connection) -> Result<()> {
    let result: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if result != "ok" {
        bail!("Database integrity check failed: {result}")
    }
    Ok(())
}

fn dir_is_empty(path: &Path) -> Result<bool> {
    Ok(!path.exists() || std::fs::read_dir(path)?.next().is_none())
}

impl Engine {
    /// Write a backup into the new directory `target`.
    pub fn backup(&self, target: &Path) -> Result<Value> {
        if !dir_is_empty(target)? {
            bail!(
                "Backup target {} exists and is not empty; choose a new directory",
                target.display()
            )
        }
        std::fs::create_dir_all(target)?;
        let db_path = target.join("nodin-rust.sqlite");
        let text = db_path.to_str().context("Backup path must be UTF-8")?;
        self.db
            .lock()
            .unwrap()
            .execute("VACUUM INTO ?1", [text])
            .context("Backup failed")?;
        let copy = Connection::open(&db_path)?;
        integrity(&copy)?;
        let schema = schema::schema_version(&copy)?;
        let hashes: Vec<(String, i64)> = {
            let mut s = copy.prepare("SELECT hash,size FROM blobs WHERE refs>0 ORDER BY hash")?;
            let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let count = |table: &str| -> Result<i64> {
            Ok(copy.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?)
        };
        let counts = json!({
            "workflows": count("workflows")?, "versions": count("versions")?,
            "runs": count("runs")?, "grants": count("grants")?,
            "credentials": count("credentials")?, "plugins": count("plugins")?,
        });
        let credentials: Vec<String> = {
            let mut s = copy.prepare("SELECT id FROM credentials ORDER BY id")?;
            let rows = s.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        drop(copy);
        let mut blobs = vec![];
        for (hash, size) in hashes {
            let bytes = store::blob_read(&self.root, &hash)?;
            let to = store::blob_path(target, &hash);
            std::fs::create_dir_all(to.parent().unwrap())?;
            std::fs::write(&to, bytes)?;
            blobs.push(json!({"hash": hash, "size": size}));
        }
        let manifest = json!({
            "format": BACKUP_FORMAT, "version": BACKUP_VERSION,
            "created": now(), "schema": schema,
            "database": {"file": "nodin-rust.sqlite", "sha256": sha256_file(&db_path)?,
                         "size": std::fs::metadata(&db_path)?.len()},
            "blobs": blobs, "counts": counts,
            "credentialsNeedingReentry": credentials,
            "secrets": "not included: credential values stay in this machine's credential store",
        });
        std::fs::write(
            target.join("manifest.json"),
            serde_json::to_vec_pretty(&manifest)?,
        )?;
        Ok(json!({"backup": target, "manifest": manifest}))
    }

    /// Mark or unmark a run as pinned (exempt from retention).
    pub fn pin_run(&self, id: &str, pinned: bool) -> Result<Value> {
        let changed = self.db.lock().unwrap().execute(
            "UPDATE runs SET pinned=? WHERE id=?",
            params![pinned as i64, id],
        )?;
        if changed == 0 {
            bail!("Execution not found")
        }
        Ok(json!({"id": id, "pinned": pinned}))
    }

    /// Delete finished, unpinned runs older than `older_than_days` and/or
    /// beyond the newest `keep` of each workflow. `workflow` limits the sweep;
    /// `dry_run` only reports. Running, queued, waiting and interrupted runs
    /// are never deleted.
    pub fn prune_runs(
        &self,
        older_than_days: Option<f64>,
        keep: Option<usize>,
        workflow: Option<&str>,
        dry_run: bool,
    ) -> Result<Value> {
        if older_than_days.is_none() && keep.is_none() {
            bail!("Give --older-than DAYS and/or --keep N")
        }
        if older_than_days.is_some_and(|d| !d.is_finite() || d < 0.0) {
            bail!("--older-than must be zero or more days")
        }
        let statuses = PRUNABLE.map(|s| format!("'{s}'")).join(",");
        let candidates: Vec<String> = {
            let db = self.db.lock().unwrap();
            let mut ids = BTreeSet::new();
            if let Some(days) = older_than_days {
                let mut s = db.prepare(&format!(
                    "SELECT id FROM runs WHERE pinned=0 AND status IN({statuses}) AND created<? AND (? IS NULL OR workflow_id=?)"
                ))?;
                let rows = s
                    .query_map(params![now() - days * 86400.0, workflow, workflow], |r| {
                        r.get::<_, String>(0)
                    })?;
                for row in rows {
                    ids.insert(row?);
                }
            }
            if let Some(keep) = keep {
                let mut s = db.prepare(&format!(
                    "SELECT id FROM (SELECT id, status, pinned, ROW_NUMBER() OVER (PARTITION BY workflow_id ORDER BY created DESC, id DESC) AS n
                     FROM runs WHERE (? IS NULL OR workflow_id=?)) WHERE n>? AND pinned=0 AND status IN({statuses})"
                ))?;
                let rows = s.query_map(params![workflow, workflow, keep as i64], |r| {
                    r.get::<_, String>(0)
                })?;
                for row in rows {
                    ids.insert(row?);
                }
            }
            ids.into_iter().collect()
        };
        if dry_run {
            return Ok(json!({"dryRun": true, "runs": candidates.len(), "ids": candidates}));
        }
        let mut deleted = 0;
        for chunk in candidates.chunks(200) {
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            for id in chunk {
                // Re-check inside the transaction: never delete a run that
                // started moving again.
                let still: i64 = tx.query_row(
                    &format!("SELECT COUNT(*) FROM runs WHERE id=? AND pinned=0 AND status IN({statuses})"),
                    [id],
                    |r| r.get(0),
                )?;
                if still == 0 {
                    continue;
                }
                tx.execute(
                    "UPDATE blobs SET refs=refs-1 WHERE hash IN (SELECT blob FROM node_runs WHERE run_id=? AND blob IS NOT NULL)",
                    [id],
                )?;
                for sql in [
                    "DELETE FROM node_runs WHERE run_id=?",
                    "DELETE FROM run_snapshots WHERE run_id=?",
                    "DELETE FROM run_events WHERE run_id=?",
                    "DELETE FROM jobs WHERE run_id=?",
                    "DELETE FROM wakeups WHERE run_id=?",
                    "DELETE FROM cancellations WHERE id=?",
                    "DELETE FROM runs WHERE id=?",
                ] {
                    tx.execute(sql, [id])?;
                }
                deleted += 1;
            }
            grants::audit(
                &tx,
                &self.actor,
                "runs.pruned",
                workflow,
                None,
                json!({"runs": chunk.len(), "olderThanDays": older_than_days, "keep": keep}),
            )?;
            tx.commit()?;
        }
        let blobs = self.collect_blobs()?;
        Ok(json!({"deleted": deleted, "blobsRemoved": blobs}))
    }

    /// Apply each workflow's `settings.retention` (`maxAgeDays`, `maxRuns`).
    /// Workflows without a policy keep their history.
    pub fn retention_sweep(&self) -> Result<Value> {
        let mut report = vec![];
        for summary in self.list()? {
            let id = summary["id"].as_str().unwrap_or_default().to_owned();
            let Ok(w) = self.workflow(&id) else { continue };
            let policy = &w.settings["retention"];
            let days = policy["maxAgeDays"].as_f64();
            let keep = policy["maxRuns"].as_u64().map(|n| n as usize);
            if days.is_none() && keep.is_none() {
                continue;
            }
            let result = self.prune_runs(days, keep, Some(&id), false)?;
            report.push(json!({"workflow": id, "deleted": result["deleted"]}));
        }
        Ok(json!(report))
    }

    /// SHA-256 over the logical content (workflows, versions, run records,
    /// grants, plugins, schedules), independent of storage layout; equal
    /// digests mean equal content (backup round trip, LF-15).
    pub fn content_digest(&self) -> Result<String> {
        let mut hasher = sha2::Sha256::new();
        let tables = [
            "SELECT id||char(31)||version||char(31)||body FROM workflows ORDER BY id",
            "SELECT id||char(31)||version||char(31)||body FROM versions ORDER BY id, version",
            "SELECT id||char(31)||workflow_id||char(31)||family||char(31)||capability||char(31)||alias||char(31)||scope||char(31)||state FROM grants ORDER BY id",
            "SELECT id||char(31)||body FROM plugins ORDER BY id",
            "SELECT workflow_id||char(31)||interval||char(31)||due_at FROM wakeups WHERE kind='schedule' ORDER BY workflow_id",
        ];
        let ids: Vec<String> = {
            let db = self.db.lock().unwrap();
            for sql in tables {
                let mut s = db.prepare(sql)?;
                let rows = s.query_map([], |r| r.get::<_, String>(0))?;
                for row in rows {
                    hasher.update(row?.as_bytes());
                    hasher.update([30]);
                }
            }
            let mut s = db.prepare("SELECT id FROM runs ORDER BY id")?;
            let rows = s.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for id in ids {
            hasher.update(self.run_record(&id)?.to_string().as_bytes());
            hasher.update([30]);
        }
        Ok(hex::encode(hasher.finalize()))
    }
}

/// Restore a backup directory into an empty or new home. Returns a report.
pub fn restore(backup: &Path, home: &Path) -> Result<Value> {
    if home.join("nodin-rust.sqlite").exists() || !dir_is_empty(home)? {
        bail!(
            "Restore target {} is not empty. Restore only into a new or empty NODIN_HOME; nothing was changed",
            home.display()
        )
    }
    let manifest: Value = serde_json::from_slice(
        &std::fs::read(backup.join("manifest.json")).context("Backup manifest missing")?,
    )?;
    if manifest["format"] != BACKUP_FORMAT || manifest["version"].as_u64() != Some(BACKUP_VERSION) {
        bail!("Not a nodin backup (unknown format or version)")
    }
    let source = backup.join("nodin-rust.sqlite");
    if sha256_file(&source)? != manifest["database"]["sha256"].as_str().unwrap_or_default() {
        bail!("Backup database does not match its manifest hash; it may be damaged")
    }
    {
        let db = Connection::open_with_flags(&source, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        integrity(&db)?;
        let version = schema::schema_version(&db)?;
        if version > SCHEMA_VERSION {
            bail!(
                "This backup uses schema version {version}, newer than this binary supports ({SCHEMA_VERSION}). Install a newer nodin release to restore it"
            )
        }
    }
    // Verify every blob before writing anything.
    let blobs = manifest["blobs"].as_array().cloned().unwrap_or_default();
    for b in &blobs {
        store::blob_read(backup, b["hash"].as_str().unwrap_or_default())?;
    }
    std::fs::create_dir_all(home)?;
    let tmp = home.join(".nodin-rust.sqlite.restoring");
    std::fs::copy(&source, &tmp)?;
    File::open(&tmp)?.sync_all()?;
    std::fs::rename(&tmp, home.join("nodin-rust.sqlite"))?;
    for b in &blobs {
        let hash = b["hash"].as_str().unwrap_or_default();
        store::blob_write(home, &store::blob_read(backup, hash)?)?;
    }
    let engine = Engine::open(home)?.with_actor("restore");
    let report = engine.check_restored_credentials()?;
    Ok(json!({
        "restored": home, "schema": SCHEMA_VERSION, "fromSchema": manifest["schema"],
        "blobs": blobs.len(), "counts": manifest["counts"], "credentials": report,
        "digest": engine.content_digest()?,
    }))
}

impl Engine {
    /// After a restore: credential grants whose secret is missing from this
    /// machine's credential store become invalid (fail closed, audited).
    fn check_restored_credentials(&self) -> Result<Value> {
        let rows: Vec<(String, String)> = {
            let db = self.db.lock().unwrap();
            let mut s = db.prepare("SELECT id, store_key FROM credentials ORDER BY id")?;
            let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut missing = vec![];
        let mut unverified = vec![];
        for (id, key) in rows {
            let profile: String = self.db.lock().unwrap().query_row(
                "SELECT value FROM local_settings WHERE key='credential_profile'",
                [],
                |r| r.get(0),
            )?;
            let present = keyring::Entry::new(&format!("nodin.{profile}"), &key)
                .map_err(|e| anyhow::anyhow!("{e}"))
                .and_then(|entry| match entry.get_password() {
                    Ok(_) => Ok(true),
                    Err(keyring::Error::NoEntry) => Ok(false),
                    Err(e) => Err(anyhow::anyhow!("{e}")),
                });
            match present {
                Ok(true) => {}
                Ok(false) => missing.push(id),
                Err(_) => unverified.push(id),
            }
        }
        let mut invalidated = 0;
        if !missing.is_empty() {
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            for id in &missing {
                let n = tx.execute(
                    "UPDATE grants SET state='invalid' WHERE family='credential' AND alias=? AND state='valid'",
                    [id],
                )?;
                invalidated += n;
                grants::audit(
                    &tx,
                    &self.actor,
                    "grant.invalidated_on_restore",
                    None,
                    Some(id),
                    json!({"reason": "credential secret not in this machine's credential store", "grants": n}),
                )?;
            }
            tx.commit()?;
        }
        Ok(json!({
            "needReentry": missing, "grantsInvalidated": invalidated,
            "unverified": unverified,
            "note": "Credential values are never part of a backup. Re-enter missing credentials with n3n credentials set, then re-approve their grants",
        }))
    }
}

/// Filesystems on which SQLite's WAL locking is unsafe (M-13).
#[derive(Debug, PartialEq, Eq)]
pub enum FsKind {
    Local,
    Network(String),
}

/// Classify a Linux `statfs` magic number.
pub fn linux_fs_kind(magic: i64) -> FsKind {
    match magic as u32 {
        0x6969 => FsKind::Network("NFS".into()),
        0x517B => FsKind::Network("SMB".into()),
        0xFF53_4D42 => FsKind::Network("CIFS".into()),
        0xFE53_4D42 => FsKind::Network("SMB2".into()),
        0x7375_7245 => FsKind::Network("Coda".into()),
        0x5346_414F => FsKind::Network("AFS".into()),
        0x0BD0_0BD0 => FsKind::Network("Lustre".into()),
        0x0102_1997 => FsKind::Network("9P".into()),
        _ => FsKind::Local,
    }
}

/// Classify a macOS `f_fstypename`.
pub fn mac_fs_kind(name: &str) -> FsKind {
    match name {
        "nfs" | "smbfs" | "afpfs" | "webdav" | "cifs" => FsKind::Network(name.to_owned()),
        _ => FsKind::Local,
    }
}

/// The filesystem kind of `path` (local when it cannot be determined).
pub fn fs_kind(path: &Path) -> FsKind {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return FsKind::Local;
        };
        let mut st: libc::statfs = unsafe { std::mem::zeroed() };
        // SAFETY: `c` is a valid NUL-terminated path and `st` a writable statfs.
        if unsafe { libc::statfs(c.as_ptr(), &mut st) } == 0 {
            return linux_fs_kind(st.f_type as i64);
        }
        FsKind::Local
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return FsKind::Local;
        };
        let mut st: libc::statfs = unsafe { std::mem::zeroed() };
        // SAFETY: `c` is a valid NUL-terminated path and `st` a writable statfs.
        if unsafe { libc::statfs(c.as_ptr(), &mut st) } == 0 {
            let name: Vec<u8> = st
                .f_fstypename
                .iter()
                .take_while(|&&b| b != 0)
                .map(|&b| b as u8)
                .collect();
            return mac_fs_kind(&String::from_utf8_lossy(&name));
        }
        FsKind::Local
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let text = path.to_string_lossy();
        if text.starts_with("\\\\") && !text.starts_with("\\\\?\\") {
            return FsKind::Network("UNC share".into());
        }
        let Some(root) = path.ancestors().last() else {
            return FsKind::Local;
        };
        let wide: Vec<u16> = root
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        #[link(name = "kernel32")]
        extern "system" {
            fn GetDriveTypeW(root: *const u16) -> u32;
        }
        // SAFETY: `wide` is a NUL-terminated UTF-16 path.
        if unsafe { GetDriveTypeW(wide.as_ptr()) } == 4 {
            return FsKind::Network("network drive".into());
        }
        FsKind::Local
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = path;
        FsKind::Local
    }
}
