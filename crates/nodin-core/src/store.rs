//! Normalized run storage (ADR-003, ADR-014; Milestone H1).
//!
//! A run record is the JSON document that [`Engine::run_record`] returns. Since
//! H1 it is no longer stored as one body that every checkpoint rewrites; it is
//! split into **pieces**:
//!
//! | Piece | Row | Written |
//! |---|---|---|
//! | head: every top-level key except those below | `runs.body` (`format = 2`) | each checkpoint (small) |
//! | `workflow`, `nodeTypes`, `input` | `run_snapshots` | once, when the run starts |
//! | each node record, at any depth | `node_runs` (`kind = 'node'`) | when that node changes |
//! | each kept loop iteration result | `node_runs` (`kind = 'iter'`) | once per iteration |
//! | run and sub-workflow variables | `node_runs` (`kind = 'vars'`) | when a variable is set |
//!
//! A node piece is its record without nested frames (`frame.nodes`,
//! `child.nodes`, `child.vars`) and with `iterations` replaced by their count.
//! Pieces are keyed by the record's JSON pointer, so reassembly is exact.
//! A checkpoint writes the head plus the pieces that changed, in one
//! transaction: its cost depends on the size of the change, not of the run.
//!
//! Rows written before H1 keep `format = 1`: their body is the whole record.
//! Both formats are readable; schema 9 converts format-1 rows one by one,
//! each in its own transaction and only after checking that the converted
//! form reassembles to an identical record, so an interrupted conversion
//! simply continues at the next start.
//!
//! Pieces larger than [`INLINE_LIMIT`] are stored in the content-addressed
//! blob store (`blobs/sha256/<aa>/<hash>`): written to a temporary file,
//! synced and renamed; verified against their hash on every read; counted
//! in the `blobs` table and removed when no row references them.
use super::*;
use sha2::Digest;
use std::io::Write;

/// Largest piece kept inline in SQLite; larger pieces become blobs.
pub const INLINE_LIMIT: usize = 64 * 1024;
/// Top-level keys stored once in `run_snapshots`.
const SNAPSHOT_KEYS: [&str; 3] = ["workflow", "nodeTypes", "input"];

/// What changed in a run record since its last checkpoint.
pub(crate) enum Change<'a> {
    /// The node record at this pointer (without its nested frames).
    Node(&'a str),
    /// Iteration `index` of the loop whose record is at this pointer.
    Iteration(&'a str, usize),
    /// The variables object at this pointer (`/vars` or `<sub>/child/vars`).
    Vars(&'a str),
    /// Remove every piece below this pointer prefix (it ends with `/`).
    Clear(String),
    /// Append a run event.
    Event(&'a str, Option<&'a str>, Value),
}

pub(crate) fn split_ptr(ptr: &str) -> Vec<String> {
    ptr.split('/')
        .skip(1)
        .map(|p| p.replace("~1", "/").replace("~0", "~"))
        .collect()
}
fn get<'a>(r: &'a Value, ptr: &str) -> Option<&'a Value> {
    r.pointer(ptr)
}
fn put(r: &mut Value, ptr: &str, value: Value) {
    let mut v = r;
    for key in split_ptr(ptr) {
        if !v.is_object() {
            *v = json!({});
        }
        v = v.as_object_mut().unwrap().entry(key).or_insert(Value::Null);
    }
    *v = value;
}

/// The head of a record: everything except snapshot keys, nodes and `vars`.
pub(crate) fn head_of(r: &Value) -> Value {
    let mut head = serde_json::Map::new();
    if let Some(o) = r.as_object() {
        for (k, v) in o {
            if !SNAPSHOT_KEYS.contains(&k.as_str()) && k != "nodes" && k != "vars" {
                head.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(head)
}

/// A node record without its nested frames.
pub(crate) fn piece_of(rec: &Value) -> Value {
    let Some(o) = rec.as_object() else {
        return rec.clone();
    };
    let mut piece = serde_json::Map::new();
    for (k, v) in o {
        match (k.as_str(), v) {
            ("iterations", Value::Array(items)) => {
                piece.insert(k.clone(), json!(items.len()));
            }
            ("frame" | "child", Value::Object(inner)) => {
                let kept = inner
                    .iter()
                    .filter(|(ik, _)| *ik != "nodes" && !(k == "child" && *ik == "vars"))
                    .map(|(ik, iv)| (ik.clone(), iv.clone()))
                    .collect();
                piece.insert(k.clone(), Value::Object(kept));
            }
            _ => {
                piece.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(piece)
}

/// Every piece of a record: `(path, kind, index, value)`.
pub(crate) fn pieces(r: &Value) -> Vec<(String, &'static str, i64, Value)> {
    fn walk(nodes: &Value, base: &str, out: &mut Vec<(String, &'static str, i64, Value)>) {
        let Some(records) = nodes.as_object() else {
            return;
        };
        for (id, rec) in records {
            let ptr = format!("{base}/nodes/{}", id.replace('~', "~0").replace('/', "~1"));
            out.push((ptr.clone(), "node", 0, piece_of(rec)));
            if let Some(items) = rec.get("iterations").and_then(Value::as_array) {
                for (i, item) in items.iter().enumerate() {
                    out.push((
                        format!("{ptr}/iterations/{i}"),
                        "iter",
                        i as i64,
                        item.clone(),
                    ));
                }
            }
            if let Some(inner) = rec.get("frame").and_then(|f| f.get("nodes")) {
                walk(inner, &format!("{ptr}/frame"), out);
            }
            if let Some(child) = rec.get("child") {
                if let Some(inner) = child.get("nodes") {
                    walk(inner, &format!("{ptr}/child"), out);
                }
                if let Some(vars) = child.get("vars") {
                    out.push((format!("{ptr}/child/vars"), "vars", 0, vars.clone()));
                }
            }
        }
    }
    let mut out = vec![];
    if let Some(nodes) = r.get("nodes") {
        walk(nodes, "", &mut out);
    }
    if let Some(vars) = r.get("vars") {
        out.push(("/vars".into(), "vars", 0, vars.clone()));
    }
    out
}

/// Rebuild a record from its head, snapshot and pieces.
pub(crate) fn assemble(
    head: Value,
    snapshot: Option<(Option<Value>, Option<Value>, Option<Value>)>,
    mut rows: Vec<(String, String, i64, Value)>,
) -> Result<Value> {
    let mut r = head;
    if !r.is_object() {
        bail!("Corrupt run head")
    }
    r["nodes"] = json!({});
    if let Some((workflow, types, input)) = snapshot {
        for (key, value) in SNAPSHOT_KEYS.iter().zip([workflow, types, input]) {
            if let Some(v) = value {
                r[*key] = v;
            }
        }
    }
    // Parents before children; iterations in order.
    rows.sort_by(|a, b| {
        let depth = |p: &str| p.matches('/').count();
        depth(&a.0)
            .cmp(&depth(&b.0))
            .then(a.2.cmp(&b.2))
            .then(a.0.cmp(&b.0))
    });
    let mut iterations: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for (path, kind, _, value) in rows {
        match kind.as_str() {
            "node" => {
                let mut value = value;
                for nested in ["frame", "child"] {
                    if let Some(inner) = value.get_mut(nested).and_then(Value::as_object_mut) {
                        inner.entry("nodes").or_insert_with(|| json!({}));
                    }
                }
                put(&mut r, &path, value);
            }
            "vars" => put(&mut r, &path, value),
            "iter" => {
                let owner = path
                    .rsplit_once("/iterations/")
                    .map(|(o, _)| o.to_owned())
                    .context("Corrupt iteration path")?;
                iterations.entry(owner).or_default().push(value);
            }
            other => bail!("Unknown run piece kind {other}"),
        }
    }
    for (owner, items) in iterations {
        let rec = r
            .pointer_mut(&owner)
            .context("Iteration without its loop record")?;
        rec["iterations"] = Value::Array(items);
    }
    // Loops whose kept count says how many iterations must be present.
    fn check(nodes: &mut Value) -> Result<()> {
        let Some(records) = nodes.as_object_mut() else {
            return Ok(());
        };
        for rec in records.values_mut() {
            if let Some(n) = rec.get("iterations").and_then(Value::as_u64) {
                if n == 0 {
                    rec["iterations"] = json!([]);
                } else {
                    bail!("Run record is missing loop iterations")
                }
            } else if let Some(items) = rec.get("iterations").and_then(Value::as_array) {
                let _ = items;
            }
            for nested in ["frame", "child"] {
                if let Some(inner) = rec.get_mut(nested).and_then(|f| f.get_mut("nodes")) {
                    check(inner)?;
                }
            }
        }
        Ok(())
    }
    check(&mut r["nodes"])?;
    Ok(r)
}

/// Content-addressed blob path.
pub(crate) fn blob_path(root: &Path, hash: &str) -> PathBuf {
    root.join("blobs")
        .join("sha256")
        .join(&hash[..2])
        .join(hash)
}

/// Write a blob (temporary file, fsync, rename; mode 0600). Returns its hash.
pub(crate) fn blob_write(root: &Path, bytes: &[u8]) -> Result<String> {
    let hash = hex::encode(sha2::Sha256::digest(bytes));
    let path = blob_path(root, &hash);
    if path.exists() {
        return Ok(hash);
    }
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{hash}.{}.tmp", uuid::Uuid::new_v4().simple()));
    {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, &path)?;
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(hash)
}

/// Read a blob and verify its hash.
pub(crate) fn blob_read(root: &Path, hash: &str) -> Result<Vec<u8>> {
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("Invalid blob reference")
    }
    let bytes = std::fs::read(blob_path(root, hash))
        .with_context(|| format!("Blob {hash} is missing; run n3n doctor"))?;
    if hex::encode(sha2::Sha256::digest(&bytes)) != hash {
        bail!("Blob {hash} failed its integrity check (content does not match its hash); run n3n doctor")
    }
    Ok(bytes)
}

/// Statistics of one checkpoint, recorded for benchmarks (LF-3).
#[derive(Clone, Copy, Debug)]
pub struct CheckpointStat {
    pub bytes: usize,
    pub micros: u128,
}

impl Engine {
    /// Store one piece, inline or as a blob, replacing an earlier one.
    fn put_piece(
        &self,
        tx: &Connection,
        run: &str,
        path: &str,
        kind: &str,
        index: i64,
        value: &Value,
    ) -> Result<usize> {
        let text = value.to_string();
        let size = text.len();
        let (body, blob) = if size > INLINE_LIMIT {
            let hash = blob_write(&self.root, text.as_bytes())?;
            tx.execute(
                "INSERT INTO blobs(hash,size,refs) VALUES(?,?,1) ON CONFLICT(hash) DO UPDATE SET refs=refs+1",
                params![hash, size as i64],
            )?;
            (None, Some(hash))
        } else {
            (Some(text), None)
        };
        let old: Option<Option<String>> = tx
            .query_row(
                "SELECT blob FROM node_runs WHERE run_id=? AND path=?",
                params![run, path],
                |r| r.get(0),
            )
            .ok();
        if let Some(Some(hash)) = old {
            tx.execute("UPDATE blobs SET refs=refs-1 WHERE hash=?", [hash])?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO node_runs(run_id,path,kind,idx,body,blob) VALUES(?,?,?,?,?,?)",
            params![run, path, kind, index, body, blob],
        )?;
        Ok(size)
    }

    /// Delete the pieces of `run` under `prefix` (all pieces when empty).
    fn clear_pieces(&self, tx: &Connection, run: &str, prefix: &str) -> Result<()> {
        if prefix.is_empty() {
            tx.execute(
                "UPDATE blobs SET refs=refs-1 WHERE hash IN (SELECT blob FROM node_runs WHERE run_id=? AND blob IS NOT NULL)",
                [run],
            )?;
            tx.execute("DELETE FROM node_runs WHERE run_id=?", [run])?;
            return Ok(());
        }
        let upper = format!("{}0", &prefix[..prefix.len() - 1]);
        tx.execute(
            "UPDATE blobs SET refs=refs-1 WHERE hash IN (SELECT blob FROM node_runs WHERE run_id=? AND path>=? AND path<? AND blob IS NOT NULL)",
            params![run, prefix, upper],
        )?;
        tx.execute(
            "DELETE FROM node_runs WHERE run_id=? AND path>=? AND path<?",
            params![run, prefix, upper],
        )?;
        Ok(())
    }

    fn write_head(&self, tx: &Connection, r: &Value) -> Result<usize> {
        let head = head_of(r).to_string();
        let size = head.len();
        let changed = tx.execute(
            "UPDATE runs SET workflow_id=?,status=?,body=?,created=?,finished=?,format=2 WHERE id=?",
            params![
                r["workflow_id"].as_str(),
                r["status"].as_str(),
                head,
                r["created"].as_f64(),
                r["finished"].as_f64(),
                r["id"].as_str()
            ],
        )?;
        if changed == 0 {
            bail!("Execution record is missing")
        }
        Ok(size)
    }

    pub(crate) fn append_event(
        tx: &Connection,
        run: &str,
        kind: &str,
        node: Option<&str>,
        data: &Value,
    ) -> Result<()> {
        // Run events are a sink for LF-13: secrets never reach them.
        let mut data = data.clone();
        crate::logging::redact_value(&mut data);
        let trace: Option<String> = tx.query_row(
            "INSERT INTO run_events(run_id,at,kind,node,trace_id,data) VALUES(?,?,?,?,(SELECT trace_id FROM runs WHERE id=?),?) RETURNING trace_id",
            params![run, now(), kind, node, run, data.to_string()],
            |r| r.get(0),
        )?;
        // Every run event is also a log line (ADR-009), already redacted.
        let trace = trace.unwrap_or_default();
        if kind.starts_with("node.") {
            tracing::debug!(target: "nodin::run", run, trace = %trace, node, event = kind, data = %data);
        } else if kind.ends_with("failed")
            || kind.ends_with("interrupted")
            || kind.ends_with("timed_out")
        {
            tracing::warn!(target: "nodin::run", run, trace = %trace, node, event = kind, data = %data);
        } else {
            tracing::info!(target: "nodin::run", run, trace = %trace, node, event = kind, data = %data);
        }
        Ok(())
    }

    /// Write a new run: header, snapshot and all pieces.
    pub(crate) fn insert_run(&self, tx: &Connection, r: &Value) -> Result<()> {
        let id = r["id"].as_str().context("Missing execution id")?;
        let mut trace = [0u8; 16];
        getrandom::fill(&mut trace).map_err(|e| anyhow::anyhow!("No secure random source: {e}"))?;
        tx.execute(
            "INSERT INTO runs(id,workflow_id,status,body,created,format,trace_id) VALUES(?,?,?,'{}',?,2,?)",
            params![
                id,
                r["workflow_id"].as_str(),
                r["status"].as_str(),
                r["created"].as_f64(),
                hex::encode(trace)
            ],
        )?;
        self.write_snapshot(tx, r)?;
        self.write_all(tx, r)?;
        Ok(())
    }

    fn write_snapshot(&self, tx: &Connection, r: &Value) -> Result<()> {
        let text = |k: &str| r.get(k).map(Value::to_string);
        tx.execute(
            "INSERT OR REPLACE INTO run_snapshots(run_id,workflow,node_types,input) VALUES(?,?,?,?)",
            params![r["id"].as_str(), text("workflow"), text("nodeTypes"), text("input")],
        )?;
        Ok(())
    }

    /// Rewrite every piece and the head (used when a run pauses, finishes or
    /// is claimed: once per state change, never per node).
    pub(crate) fn write_all(&self, tx: &Connection, r: &Value) -> Result<()> {
        let id = r["id"].as_str().context("Missing execution id")?;
        let format: i64 = tx
            .query_row("SELECT format FROM runs WHERE id=?", [id], |row| row.get(0))
            .context("Execution record is missing")?;
        if format == 1 {
            // A run stored before H1 converts on its first write.
            self.write_snapshot(tx, r)?;
        }
        self.clear_pieces(tx, id, "")?;
        for (path, kind, index, value) in pieces(r) {
            self.put_piece(tx, id, &path, kind, index, &value)?;
        }
        self.write_head(tx, r)?;
        Ok(())
    }

    /// Checkpoint the changed parts of a run in one transaction.
    pub(crate) fn checkpoint_changes(&self, r: &Value, changes: &[Change<'_>]) -> Result<()> {
        let started = std::time::Instant::now();
        let id = r["id"].as_str().context("Missing execution id")?;
        let mut bytes = 0;
        {
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            self.check_lease(&tx, id)?;
            for change in changes {
                match change {
                    Change::Node(ptr) => {
                        let rec = get(r, ptr).context("Checkpoint of a missing node record")?;
                        bytes += self.put_piece(&tx, id, ptr, "node", 0, &piece_of(rec))?;
                    }
                    Change::Iteration(ptr, index) => {
                        let item = get(r, &format!("{ptr}/iterations/{index}"))
                            .context("Checkpoint of a missing iteration")?;
                        bytes += self.put_piece(
                            &tx,
                            id,
                            &format!("{ptr}/iterations/{index}"),
                            "iter",
                            *index as i64,
                            item,
                        )?;
                    }
                    Change::Vars(ptr) => {
                        if let Some(vars) = get(r, ptr) {
                            bytes += self.put_piece(&tx, id, ptr, "vars", 0, vars)?;
                        }
                    }
                    Change::Clear(prefix) => self.clear_pieces(&tx, id, prefix)?,
                    Change::Event(kind, node, data) => {
                        Self::append_event(&tx, id, kind, *node, data)?
                    }
                }
            }
            bytes += self.write_head(&tx, r)?;
            tx.commit()?;
        }
        if let Some(stats) = &self.stats {
            stats.lock().unwrap().push(CheckpointStat {
                bytes,
                micros: started.elapsed().as_micros(),
            });
        }
        if self.verify {
            let stored = self.run_record(id)?;
            // Floats round-trip exactly (`float_roundtrip`).
            let expected = r;
            if &stored != expected {
                panic!(
                    "Checkpoint verification failed for run {id}: stored record differs\nstored:   {stored}\nexpected: {r}"
                );
            }
        }
        Ok(())
    }

    /// Rewrite a whole run (pause, finish, claim, recovery).
    pub(crate) fn checkpoint(&self, r: &Value) -> Result<()> {
        let id = r["id"].as_str().context("Missing execution id")?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        self.check_lease(&tx, id)?;
        self.write_all(&tx, r)?;
        tx.commit()?;
        Ok(())
    }

    /// Load a run record from either storage format.
    pub(crate) fn load_run(&self, db: &Connection, id: &str) -> Result<Value> {
        let (format, body): (i64, String) = db
            .query_row("SELECT format,body FROM runs WHERE id=?", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .context("Execution not found")?;
        if format == 1 {
            return Ok(serde_json::from_str(&body)?);
        }
        let head: Value = serde_json::from_str(&body)?;
        let snapshot = db
            .query_row(
                "SELECT workflow,node_types,input FROM run_snapshots WHERE run_id=?",
                [id],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .ok();
        let parse = |t: Option<String>| -> Result<Option<Value>> {
            t.map(|t| serde_json::from_str(&t).map_err(Into::into))
                .transpose()
        };
        let snapshot = match snapshot {
            Some((w, t, i)) => Some((parse(w)?, parse(t)?, parse(i)?)),
            None => None,
        };
        let mut s = db.prepare("SELECT path,kind,idx,body,blob FROM node_runs WHERE run_id=?")?;
        let rows = s.query_map([id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })?;
        let mut pieces = vec![];
        for row in rows {
            let (path, kind, idx, body, blob) = row?;
            let value: Value = match (body, blob) {
                (Some(b), _) => serde_json::from_str(&b)?,
                (None, Some(hash)) => serde_json::from_slice(&blob_read(&self.root, &hash)?)?,
                _ => bail!("Run piece {path} has no content"),
            };
            pieces.push((path, kind, idx, value));
        }
        assemble(head, snapshot, pieces)
    }

    /// Convert format-1 rows (whole JSON bodies) to pieces. Each row is
    /// converted in its own transaction, only if the result reassembles to
    /// an identical record; otherwise it stays readable in format 1.
    /// Returns `(converted, kept)`.
    pub(crate) fn convert_legacy_runs(&self) -> Result<(usize, usize)> {
        let ids: Vec<String> = {
            let db = self.db.lock().unwrap();
            let mut s = db.prepare("SELECT id FROM runs WHERE format=1 ORDER BY created")?;
            let rows = s.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let (mut converted, mut kept) = (0, 0);
        for id in ids {
            let mut db = self.db.lock().unwrap();
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let body: Option<String> = tx
                .query_row(
                    "SELECT body FROM runs WHERE id=? AND format=1",
                    [&id],
                    |r| r.get(0),
                )
                .ok();
            let Some(body) = body else { continue };
            let Ok(original) = serde_json::from_str::<Value>(&body) else {
                kept += 1;
                continue;
            };
            if original.get("id").and_then(Value::as_str) != Some(id.as_str()) {
                kept += 1;
                continue;
            }
            let attempt = (|| -> Result<bool> {
                tx.execute(
                    "UPDATE runs SET trace_id=COALESCE(trace_id,?) WHERE id=?",
                    params![uuid::Uuid::new_v4().simple().to_string(), id],
                )?;
                self.write_snapshot(&tx, &original)?;
                self.write_all(&tx, &original)?;
                Ok(self.load_run(&tx, &id)? == original)
            })();
            match attempt {
                Ok(true) => {
                    tx.commit()?;
                    converted += 1;
                }
                _ => {
                    // Rolled back: the row keeps its original body.
                    drop(tx);
                    kept += 1;
                }
            }
        }
        Ok((converted, kept))
    }
}

impl Engine {
    /// Run events after sequence number `after`, oldest first (the live run
    /// stream clients poll; ADR-009). Events hold ids, statuses and timing,
    /// never node inputs or outputs.
    pub fn run_events(&self, run: &str, after: i64, limit: usize) -> Result<Vec<Value>> {
        let db = self.db.lock().unwrap();
        let mut s = db.prepare(
            "SELECT seq,at,kind,node,trace_id,data FROM run_events WHERE run_id=? AND seq>? ORDER BY seq LIMIT ?",
        )?;
        let rows = s.query_map(params![run, after, limit.clamp(1, 1000) as i64], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, f64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        rows.map(|row| {
            let (seq, at, kind, node, trace, data) = row?;
            Ok(
                json!({"seq": seq, "at": at, "kind": kind, "node": node, "traceId": trace,
                      "data": serde_json::from_str::<Value>(&data).unwrap_or(Value::Null)}),
            )
        })
        .collect()
    }

    /// Latest event sequence number across all runs (live refresh cursor).
    pub fn last_event(&self) -> Result<i64> {
        Ok(self.db.lock().unwrap().query_row(
            "SELECT COALESCE(MAX(seq),0) FROM run_events",
            [],
            |r| r.get(0),
        )?)
    }

    /// Verify every referenced blob and find unreferenced files (doctor).
    pub(crate) fn blob_report(&self) -> Result<Value> {
        let hashes: Vec<String> = {
            let db = self.db.lock().unwrap();
            let mut s = db.prepare("SELECT hash FROM blobs WHERE refs>0")?;
            let rows = s.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut damaged = vec![];
        for hash in &hashes {
            if blob_read(&self.root, hash).is_err() {
                damaged.push(hash.clone());
            }
        }
        let known: BTreeSet<&String> = hashes.iter().collect();
        let mut orphans = 0;
        if let Ok(dirs) = std::fs::read_dir(self.root.join("blobs").join("sha256")) {
            for dir in dirs.flatten() {
                for file in std::fs::read_dir(dir.path())
                    .into_iter()
                    .flatten()
                    .flatten()
                {
                    let name = file.file_name().to_string_lossy().into_owned();
                    if !known.contains(&name) {
                        orphans += 1;
                    }
                }
            }
        }
        Ok(json!({"referenced": hashes.len(), "damaged": damaged, "unreferenced": orphans}))
    }

    /// Delete blobs no row references (and stale temporary files).
    pub fn collect_blobs(&self) -> Result<usize> {
        let unused: Vec<String> = {
            let db = self.db.lock().unwrap();
            let mut s = db.prepare("SELECT hash FROM blobs WHERE refs<=0")?;
            let rows = s.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut removed = 0;
        for hash in unused {
            let deleted = self
                .db
                .lock()
                .unwrap()
                .execute("DELETE FROM blobs WHERE hash=? AND refs<=0", [&hash])?;
            if deleted == 1 {
                let _ = std::fs::remove_file(blob_path(&self.root, &hash));
                removed += 1;
            }
        }
        // Files never committed (a crash between writing and committing).
        let known: BTreeSet<String> = {
            let db = self.db.lock().unwrap();
            let mut s = db.prepare("SELECT hash FROM blobs")?;
            let rows = s.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if let Ok(dirs) = std::fs::read_dir(self.root.join("blobs").join("sha256")) {
            for dir in dirs.flatten() {
                for file in std::fs::read_dir(dir.path())
                    .into_iter()
                    .flatten()
                    .flatten()
                {
                    let name = file.file_name().to_string_lossy().into_owned();
                    let old = file
                        .metadata()
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .is_some_and(|age| age > Duration::from_secs(3600));
                    if !known.contains(&name) && old {
                        let _ = std::fs::remove_file(file.path());
                        removed += 1;
                    }
                }
            }
        }
        Ok(removed)
    }
}
