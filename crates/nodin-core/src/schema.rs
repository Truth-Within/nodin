//! Database schema versions, the version gate and migrations (ADR-013).
//!
//! Rules:
//! - A database whose schema is newer than [`SCHEMA_VERSION`] is refused before
//!   anything is written, so an older binary can never corrupt newer data.
//! - Before an existing database is migrated, a full copy is written with
//!   `VACUUM INTO` under `<home>/backups/`. If the copy fails, nothing is migrated.
//! - Every migration step runs in one `BEGIN IMMEDIATE` transaction and re-checks
//!   the version inside it, so concurrent processes cannot apply a step twice.
use super::*;

/// Highest schema version this binary understands.
pub const SCHEMA_VERSION: i64 = 9;

/// Versions 1–6 were created by idempotent `CREATE TABLE IF NOT EXISTS` steps.
const V1_TO_V6: &str = "
  CREATE TABLE IF NOT EXISTS migrations(version INTEGER PRIMARY KEY);
  INSERT OR IGNORE INTO migrations VALUES(1);
  CREATE TABLE IF NOT EXISTS workflows(id TEXT PRIMARY KEY,body TEXT NOT NULL,version INTEGER NOT NULL);
  CREATE TABLE IF NOT EXISTS versions(id TEXT,version INTEGER,body TEXT,PRIMARY KEY(id,version));
  CREATE TABLE IF NOT EXISTS runs(id TEXT PRIMARY KEY,workflow_id TEXT,status TEXT,body TEXT,created REAL);
  CREATE TABLE IF NOT EXISTS schedules(id TEXT PRIMARY KEY,interval REAL,next REAL);
  CREATE TABLE IF NOT EXISTS plugins(id TEXT PRIMARY KEY,body TEXT);
  CREATE TABLE IF NOT EXISTS service_control(id INTEGER PRIMARY KEY,stop INTEGER NOT NULL);
  INSERT OR IGNORE INTO migrations VALUES(2);
  CREATE TABLE IF NOT EXISTS cancellations(id TEXT PRIMARY KEY,requested REAL NOT NULL);
  INSERT OR IGNORE INTO migrations VALUES(3);
  CREATE TABLE IF NOT EXISTS file_grants(id TEXT PRIMARY KEY,workflow TEXT NOT NULL,root TEXT NOT NULL,writable INTEGER NOT NULL);
  INSERT OR IGNORE INTO migrations VALUES(4);
  CREATE TABLE IF NOT EXISTS http_grants(id TEXT PRIMARY KEY,workflow TEXT NOT NULL,origin TEXT NOT NULL,methods TEXT NOT NULL);
  INSERT OR IGNORE INTO migrations VALUES(5);
  CREATE TABLE IF NOT EXISTS local_settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
  CREATE TABLE IF NOT EXISTS credentials(id TEXT PRIMARY KEY,store_key TEXT NOT NULL UNIQUE);
  CREATE TABLE IF NOT EXISTS credential_grants(workflow TEXT NOT NULL,credential TEXT NOT NULL,definition TEXT NOT NULL,PRIMARY KEY(workflow,credential));
  INSERT OR IGNORE INTO migrations VALUES(6);";

/// Version 7: capability-bound grants and an append-only audit log.
const V7_TABLES: &str = "
  CREATE TABLE grants(
    id TEXT PRIMARY KEY,
    workflow_id TEXT NOT NULL,
    family TEXT NOT NULL CHECK(family IN ('fs','net','credential')),
    capability TEXT NOT NULL CHECK(capability IN ('fs.read','fs.write','net.http','credential.use')),
    alias TEXT NOT NULL,
    scope TEXT NOT NULL,
    uses TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('valid','invalid')),
    created REAL NOT NULL,
    created_by TEXT NOT NULL,
    UNIQUE(workflow_id,family,alias));
  CREATE INDEX grants_by_workflow ON grants(workflow_id);
  CREATE TABLE audit_events(
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    at REAL NOT NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    workflow_id TEXT,
    subject TEXT,
    detail TEXT NOT NULL);
  CREATE INDEX audit_by_workflow ON audit_events(workflow_id);
  CREATE TRIGGER audit_events_no_update BEFORE UPDATE ON audit_events
    BEGIN SELECT RAISE(ABORT,'audit events are append-only'); END;
  CREATE TRIGGER audit_events_no_delete BEFORE DELETE ON audit_events
    BEGIN SELECT RAISE(ABORT,'audit events are append-only'); END;";

/// Current schema version of an open database (0 for a new, empty database).
pub fn schema_version(db: &Connection) -> Result<i64> {
    let has_table: i64 = db.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='migrations'",
        [],
        |r| r.get(0),
    )?;
    if has_table == 0 {
        return Ok(0);
    }
    Ok(
        db.query_row("SELECT COALESCE(MAX(version),0) FROM migrations", [], |r| {
            r.get(0)
        })?,
    )
}

pub(crate) fn open_database(root: &Path) -> Result<Connection> {
    // WAL needs shared-memory locking that network filesystems do not
    // provide reliably (M-13): refuse, unless explicitly allowed, and then
    // use the rollback journal (one process at a time).
    let network = match maintenance::fs_kind(root) {
        maintenance::FsKind::Network(kind) => {
            if std::env::var("NODIN_ALLOW_NETWORK_FS").as_deref() != Ok("1") {
                bail!(
                    "The nodin home {} is on a network filesystem ({kind}). SQLite's write-ahead log is not safe there and data could be corrupted. \
                     Move NODIN_HOME to a local disk, or set NODIN_ALLOW_NETWORK_FS=1 to use the slower rollback journal with one nodin process at a time",
                    root.display()
                )
            }
            true
        }
        maintenance::FsKind::Local => false,
    };
    let db = Connection::open(root.join("nodin-rust.sqlite"))?;
    db.busy_timeout(Duration::from_secs(5))?;
    let current = schema_version(&db)?;
    if current > SCHEMA_VERSION {
        bail!(
            "This nodin database uses schema version {current}, which is newer than this binary supports ({SCHEMA_VERSION}). \
             It was not opened or changed. Install a newer nodin release to use it"
        )
    }
    // WAL checkpoints run off the write path (see `wal_maintenance`), so a
    // node checkpoint never pays for a periodic WAL copy. Commits stay
    // durable: synchronous is FULL, the SQLite default for WAL here.
    if network {
        db.execute_batch(
            "PRAGMA journal_mode=DELETE; PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;",
        )?;
    } else {
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL; PRAGMA wal_autocheckpoint=0;",
        )?;
    }
    if current > 0 && current < SCHEMA_VERSION {
        backup_before_migration(&db, root, current)?;
    }
    if current < 6 {
        db.execute_batch(V1_TO_V6)?;
    }
    if current < 7 {
        in_immediate_transaction(&db, migrate_v7)?;
    }
    if current < 8 {
        in_immediate_transaction(&db, migrate_v8)?;
    }
    if current < 9 {
        in_immediate_transaction(&db, migrate_v9)?;
    }
    db.execute(
        "INSERT OR IGNORE INTO local_settings VALUES('credential_profile',?)",
        [uuid::Uuid::new_v4().to_string()],
    )?;
    Ok(db)
}

/// WAL size that starts a background PASSIVE checkpoint.
pub const WAL_CHECKPOINT_BYTES: u64 = 4 * 1024 * 1024;
/// WAL size that forces a TRUNCATE checkpoint (briefly waits for writers).
pub const WAL_TRUNCATE_BYTES: u64 = 64 * 1024 * 1024;

/// Keep the WAL bounded from a background thread with its own connection
/// (ADR-013): PASSIVE checkpoints never block writers; TRUNCATE runs only
/// when the WAL is very large, and once when the engine is dropped. The
/// thread ends when `alive` can no longer be upgraded.
pub(crate) fn wal_maintenance(root: &Path, alive: std::sync::Weak<()>) {
    let path = root.join("nodin-rust.sqlite");
    let wal = root.join("nodin-rust.sqlite-wal");
    let _ = std::thread::Builder::new()
        .name("nodin-wal".into())
        .spawn(move || {
            let Ok(db) = Connection::open(&path) else {
                return;
            };
            let _ = db.busy_timeout(Duration::from_secs(5));
            let mut ticks = 0u32;
            loop {
                std::thread::sleep(Duration::from_millis(200));
                let live = alive.upgrade().is_some();
                ticks += 1;
                if live && !ticks.is_multiple_of(5) {
                    continue;
                }
                let size = std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
                if !live || size >= WAL_TRUNCATE_BYTES {
                    let _ = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
                } else if size >= WAL_CHECKPOINT_BYTES {
                    let _ = db.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()));
                }
                if !live {
                    return;
                }
            }
        });
}

/// Copy the whole database before a migration. Returns the backup path.
pub(crate) fn backup_before_migration(db: &Connection, root: &Path, from: i64) -> Result<PathBuf> {
    let directory = root.join("backups");
    std::fs::create_dir_all(&directory)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let suffix = &uuid::Uuid::new_v4().simple().to_string()[..8];
    let path = directory.join(format!("nodin-rust-schema{from}-{stamp}-{suffix}.sqlite"));
    let text = path.to_str().context("Backup path must be UTF-8")?;
    db.execute("VACUUM INTO ?1", [text]).with_context(|| {
        format!("Pre-migration backup failed; the database was not migrated (from schema {from})")
    })?;
    Ok(path)
}

fn in_immediate_transaction(db: &Connection, step: fn(&Connection) -> Result<()>) -> Result<()> {
    db.execute_batch("BEGIN IMMEDIATE")?;
    match step(db) {
        Ok(()) => {
            db.execute_batch("COMMIT")?;
            Ok(())
        }
        Err(error) => {
            let _ = db.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

/// Migration 8: plugin signatures, the trust store and the revocation list
/// (ADR-015). Existing plugins become "local unsigned data-only" (no signer).
fn migrate_v8(db: &Connection) -> Result<()> {
    if has_version(db, 8)? {
        return Ok(());
    }
    db.execute_batch(
        "ALTER TABLE plugins ADD COLUMN signer TEXT;
         ALTER TABLE plugins ADD COLUMN signature TEXT;
         CREATE TABLE plugin_trust(
           key_id TEXT PRIMARY KEY, public_key TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
           added REAL NOT NULL, added_by TEXT NOT NULL);
         CREATE TABLE plugin_revocations(
           kind TEXT NOT NULL CHECK(kind IN('plugin','key')), subject TEXT NOT NULL,
           reason TEXT NOT NULL, at REAL NOT NULL, actor TEXT NOT NULL,
           PRIMARY KEY(kind, subject));
         INSERT INTO migrations VALUES(8);",
    )?;
    Ok(())
}

/// Version 9 (H1): normalized run storage, run events, blobs, jobs and
/// wakeups (ADR-003, ADR-004, ADR-010, ADR-014).
///
/// Existing run rows are kept as they are (`format = 1`: whole JSON body) and
/// stay readable; they are converted to pieces afterwards, row by row
/// ([`Engine::convert_legacy_runs`]). Interval schedules move from
/// `schedules` into `wakeups` unchanged (same workflow, interval and next due
/// time), and every run already paused on a timer wait gets its wakeup.
fn migrate_v9(db: &Connection) -> Result<()> {
    if has_version(db, 9)? {
        return Ok(());
    }
    db.execute_batch(
        "ALTER TABLE runs ADD COLUMN format INTEGER NOT NULL DEFAULT 1;
         ALTER TABLE runs ADD COLUMN finished REAL;
         ALTER TABLE runs ADD COLUMN trace_id TEXT;
         ALTER TABLE runs ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
         CREATE INDEX IF NOT EXISTS runs_by_created ON runs(created DESC, id);
         CREATE INDEX IF NOT EXISTS runs_by_status ON runs(status);
         CREATE INDEX IF NOT EXISTS runs_by_workflow ON runs(workflow_id, created DESC);
         CREATE TABLE run_snapshots(
           run_id TEXT PRIMARY KEY, workflow TEXT, node_types TEXT, input TEXT);
         CREATE TABLE node_runs(
           run_id TEXT NOT NULL, path TEXT NOT NULL,
           kind TEXT NOT NULL CHECK(kind IN('node','iter','vars')),
           idx INTEGER NOT NULL DEFAULT 0, body TEXT, blob TEXT,
           PRIMARY KEY(run_id, path)) WITHOUT ROWID;
         CREATE TABLE blobs(hash TEXT PRIMARY KEY, size INTEGER NOT NULL, refs INTEGER NOT NULL);
         CREATE TABLE run_events(
           seq INTEGER PRIMARY KEY AUTOINCREMENT, run_id TEXT NOT NULL, at REAL NOT NULL,
           kind TEXT NOT NULL, node TEXT, trace_id TEXT, data TEXT NOT NULL);
         CREATE INDEX run_events_by_run ON run_events(run_id, seq);
         CREATE TABLE jobs(
           id TEXT PRIMARY KEY, run_id TEXT NOT NULL,
           kind TEXT NOT NULL CHECK(kind IN('start','resume_wait','recover','approve','resume','handler')),
           payload TEXT NOT NULL DEFAULT '{}',
           state TEXT NOT NULL CHECK(state IN('queued','claimed','done','failed','cancelled')),
           priority INTEGER NOT NULL DEFAULT 0, available_at REAL NOT NULL,
           owner TEXT, lease_expires_at REAL, attempts INTEGER NOT NULL DEFAULT 0,
           created REAL NOT NULL, finished REAL, result TEXT);
         CREATE INDEX jobs_ready ON jobs(state, priority, available_at);
         CREATE INDEX jobs_by_run ON jobs(run_id);
         CREATE TABLE wakeups(
           id TEXT PRIMARY KEY,
           kind TEXT NOT NULL CHECK(kind IN('wait','schedule','retry')),
           run_id TEXT, wait_id TEXT, workflow_id TEXT, interval REAL,
           due_at REAL NOT NULL,
           state TEXT NOT NULL CHECK(state IN('pending','fired','consumed','cancelled','failed')),
           created REAL NOT NULL, fired_at REAL, job_id TEXT, detail TEXT);
         CREATE INDEX wakeups_due ON wakeups(state, due_at);
         CREATE UNIQUE INDEX wakeups_one_per_wait ON wakeups(run_id, wait_id) WHERE kind='wait';
         CREATE UNIQUE INDEX wakeups_one_per_schedule ON wakeups(workflow_id) WHERE kind='schedule';",
    )?;
    db.execute(
        "INSERT INTO wakeups(id,kind,workflow_id,interval,due_at,state,created)
         SELECT 'schedule:'||id,'schedule',id,interval,next,'pending',? FROM schedules",
        [now()],
    )?;
    db.execute_batch("DROP TABLE schedules;")?;
    let waiting: Vec<(String, String)> = {
        let mut s = db.prepare("SELECT id, body FROM runs WHERE status='waiting_timer'")?;
        let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (id, body) in waiting {
        let Ok(r) = serde_json::from_str::<Value>(&body) else {
            continue;
        };
        let (Some(wait), Some(due)) = (r["wait"]["id"].as_str(), r["wait"]["dueAt"].as_f64())
        else {
            continue;
        };
        db.execute(
            "INSERT OR IGNORE INTO wakeups(id,kind,run_id,wait_id,due_at,state,created) VALUES(?,'wait',?,?,?,'pending',?)",
            params![uuid::Uuid::new_v4().to_string(), id, wait, due, now()],
        )?;
    }
    db.execute("INSERT INTO migrations VALUES(9)", [])?;
    Ok(())
}

fn has_version(db: &Connection, version: i64) -> Result<bool> {
    Ok(db.query_row(
        "SELECT COUNT(*) FROM migrations WHERE version=?",
        [version],
        |r| r.get::<_, i64>(0),
    )? > 0)
}

/// The current saved workflow, plugin-expanded and serialized exactly as the
/// exact-definition grants stored it. `None` if the workflow no longer exists
/// or cannot be expanded.
fn current_definition(
    db: &Connection,
    catalog: &BTreeMap<String, Plugin>,
    id: &str,
) -> Option<String> {
    let body: String = db
        .query_row("SELECT body FROM workflows WHERE id=?", [id], |r| r.get(0))
        .ok()?;
    let workflow: Workflow = serde_json::from_str(&body).ok()?;
    let expanded = plugins::expand_with(catalog, &workflow).ok()?;
    serde_json::to_string(&expanded).ok()
}

/// Migration 7: exact-definition grants become capability-bound grants.
///
/// Never wider: each old row becomes exactly one grant with an identical scope.
/// The fingerprint is computed from the definition the user approved (the one
/// stored in the old row), so it authorizes only the capability uses the user
/// reviewed. The grant starts `valid` only if that approved definition still
/// equals the current saved workflow; otherwise it starts `invalid`.
///
/// The old tables are renamed to `legacy_*` and kept for rollback analysis.
/// An older binary that opens this database recreates empty grant tables and
/// therefore fails closed (it sees no grants).
fn migrate_v7(db: &Connection) -> Result<()> {
    if has_version(db, 7)? {
        return Ok(());
    }
    db.execute_batch(V7_TABLES)?;
    let catalog = plugins::catalog(db)?;
    let mut migrated = Vec::new();
    {
        let mut query = db.prepare("SELECT id,workflow,root,writable FROM file_grants")?;
        let rows = query.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
            ))
        })?;
        for row in rows {
            let (workflow, definition, root, writable) = row?;
            let capability = if writable { "fs.write" } else { "fs.read" };
            migrated.push((
                "file_grants",
                workflow,
                definition,
                "fs",
                capability,
                grants::DEFAULT_ALIAS.to_owned(),
                json!({"root": root}),
            ));
        }
    }
    {
        let mut query = db.prepare("SELECT id,workflow,origin,methods FROM http_grants")?;
        let rows = query.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            let (workflow, definition, origin, methods) = row?;
            let methods: Value = serde_json::from_str(&methods)?;
            migrated.push((
                "http_grants",
                workflow,
                definition,
                "net",
                "net.http",
                origin.clone(),
                json!({"origin": origin, "methods": methods}),
            ));
        }
    }
    {
        let mut query =
            db.prepare("SELECT workflow,credential,definition FROM credential_grants")?;
        let rows = query.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (workflow, credential, definition) = row?;
            migrated.push((
                "credential_grants",
                workflow,
                definition,
                "credential",
                "credential.use",
                credential.clone(),
                json!({"credential": credential}),
            ));
        }
    }
    for (table, workflow, definition, family, capability, alias, scope) in migrated {
        let approved: Option<Workflow> = serde_json::from_str(&definition).ok();
        let uses = approved
            .as_ref()
            .map(|w| grants::uses_for(w, family, &alias, &scope))
            .unwrap_or_default();
        let current = current_definition(db, &catalog, &workflow);
        let state = if approved.is_some() && current.as_deref() == Some(definition.as_str()) {
            "valid"
        } else {
            "invalid"
        };
        let grant_id = uuid::Uuid::new_v4().to_string();
        db.execute(
            "INSERT INTO grants VALUES(?,?,?,?,?,?,?,?,?,?,?)",
            params![
                grant_id,
                workflow,
                family,
                capability,
                alias,
                scope.to_string(),
                serde_json::to_string(&uses)?,
                grants::fingerprint(&uses),
                state,
                now(),
                "migration-v7"
            ],
        )?;
        grants::audit(
            db,
            "migration-v7",
            "grant.migrated",
            Some(&workflow),
            Some(&grant_id),
            json!({"from": table, "capability": capability, "alias": alias, "scope": scope, "state": state}),
        )?;
    }
    db.execute_batch(
        "ALTER TABLE file_grants RENAME TO legacy_file_grants;
         ALTER TABLE http_grants RENAME TO legacy_http_grants;
         ALTER TABLE credential_grants RENAME TO legacy_credential_grants;
         INSERT INTO migrations VALUES(7);",
    )?;
    Ok(())
}
