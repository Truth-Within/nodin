//! `n3n doctor`: local health checks that never change state.
use super::*;

impl Engine {
    /// Run read-only health checks. `ok` is false when any check fails;
    /// warnings do not make the report fail.
    pub fn doctor(&self) -> Result<Value> {
        let mut checks = Vec::new();
        {
            let db = self.db.lock().unwrap();
            let integrity: Vec<String> = {
                let mut query = db.prepare("PRAGMA integrity_check")?;
                let rows = query.query_map([], |r| r.get::<_, String>(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let intact = integrity == ["ok"];
            checks.push(json!({
                "check": "database_integrity",
                "status": if intact { "pass" } else { "fail" },
                "detail": integrity.into_iter().take(20).collect::<Vec<_>>(),
            }));
            let version = schema::schema_version(&db)?;
            checks.push(json!({
                "check": "schema_version",
                "status": if version == SCHEMA_VERSION { "pass" } else { "fail" },
                "detail": {"database": version, "supported": SCHEMA_VERSION},
            }));
            let mode: String = db.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
            checks.push(json!({
                "check": "journal_mode",
                "status": if mode.eq_ignore_ascii_case("wal") { "pass" } else { "warn" },
                "detail": mode,
            }));
            let invalid: i64 = db.query_row(
                "SELECT COUNT(*) FROM grants WHERE state='invalid'",
                [],
                |r| r.get(0),
            )?;
            checks.push(json!({
                "check": "grants",
                "status": if invalid == 0 { "pass" } else { "warn" },
                "detail": {"invalid": invalid, "hint": "Invalid grants need review: the workflow's access changed after they were granted"},
            }));
            let interrupted: i64 = db.query_row(
                "SELECT COUNT(*) FROM runs WHERE status IN('running','interrupted')",
                [],
                |r| r.get(0),
            )?;
            checks.push(json!({
                "check": "runs_marked_running",
                "status": if interrupted == 0 { "pass" } else { "warn" },
                "detail": {"count": interrupted, "hint": "Runs still marked running are either active in a client or were interrupted and need reviewed recovery"},
            }));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&self.root)
                .map(|m| m.permissions().mode() & 0o777)
                .unwrap_or(0);
            checks.push(json!({
                "check": "home_permissions",
                "status": if mode & 0o077 == 0 { "pass" } else { "warn" },
                "detail": {"mode": format!("{mode:o}"), "hint": "Other users can read this nodin home; run chmod 700 on it"},
            }));
        }
        let blobs = self.blob_report()?;
        let damaged = blobs["damaged"].as_array().map_or(0, Vec::len);
        checks.push(json!({
            "check": "blobs",
            "status": if damaged > 0 { "fail" } else if blobs["unreferenced"].as_u64().unwrap_or(0) > 0 { "warn" } else { "pass" },
            "detail": blobs,
        }));
        checks.push(self.keyring_check());
        let ok = checks.iter().all(|c| c["status"] != "fail");
        Ok(json!({
            "ok": ok,
            "home": self.root,
            "schemaVersion": SCHEMA_VERSION,
            "checks": checks,
        }))
    }

    /// Probe the OS credential store with a lookup that never writes.
    fn keyring_check(&self) -> Value {
        let probe = || -> Result<&'static str> {
            let profile: String = self.db.lock().unwrap().query_row(
                "SELECT value FROM local_settings WHERE key='credential_profile'",
                [],
                |r| r.get(0),
            )?;
            let entry = keyring::Entry::new(&format!("nodin.{profile}"), "nodin-doctor-probe")
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            match entry.get_password() {
                Ok(_) | Err(keyring::Error::NoEntry) => Ok("reachable"),
                Err(e) => Err(anyhow::anyhow!("{e}")),
            }
        };
        match probe() {
            Ok(state) => json!({"check": "credential_store", "status": "pass", "detail": state}),
            Err(_) => json!({
                "check": "credential_store",
                "status": "warn",
                "detail": "Native credential store unavailable or locked; credentials cannot be used until it is unlocked",
            }),
        }
    }
}
