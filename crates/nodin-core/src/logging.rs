//! Structured logs and redaction (ADR-009, LF-13).
//!
//! - `tracing` events are written as JSON lines to
//!   `NODIN_HOME/logs/<component>.log` (0600), rotated by size.
//! - Every line passes through [`redact`] before it reaches the file, so
//!   redaction applies from the first log line. The same function cleans
//!   run events, stored error messages and crash reports.
//! - Redaction has two layers:
//!   1. exact values: every credential value this process reads or stores is
//!      remembered (in zeroizing memory) and replaced wherever it appears,
//!      including its JSON-escaped form;
//!   2. patterns: `Bearer <token>`, `Basic <token>`, and the value after a
//!      sensitive key (password, secret, token, api key, authorization,
//!      cookie) in `key=value`, `key: value` and JSON forms.
//! - A panic hook writes a redacted crash report to `logs/crash-*.json`.
//!
//! Field values are never workflow data: engine events name runs, nodes,
//! jobs and durations, not inputs or outputs.
use serde_json::{json, Map, Value};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::prelude::*;
use tracing_subscriber::registry::LookupSpan;
use zeroize::Zeroizing;

pub const REDACTED: &str = "[REDACTED]";
/// A log file is rotated when it would exceed this size.
pub const MAX_LOG_BYTES: u64 = 10 * 1024 * 1024;
/// Rotated files kept per component (`<component>.log.1` … `.5`).
pub const KEEP_LOGS: usize = 5;
const MAX_SECRETS: usize = 256;
const MIN_SECRET_LEN: usize = 4;

static SECRETS: Mutex<Vec<Zeroizing<String>>> = Mutex::new(Vec::new());

/// Remember a secret value so that it is redacted from every sink of this
/// process. Called whenever a credential value is read or stored.
pub fn remember_secret(secret: &str) {
    if secret.len() < MIN_SECRET_LEN {
        return;
    }
    let mut known = SECRETS.lock().unwrap_or_else(|e| e.into_inner());
    if known.iter().any(|s| s.as_str() == secret) {
        return;
    }
    if known.len() == MAX_SECRETS {
        known.remove(0);
    }
    known.push(Zeroizing::new(secret.to_owned()));
}

const SENSITIVE: [&str; 9] = [
    "password",
    "passwd",
    "secret",
    "token",
    "apikey",
    "api_key",
    "api-key",
    "authorization",
    "cookie",
];

/// Whether an object key names a secret (case-insensitive).
pub fn sensitive_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    SENSITIVE.iter().any(|s| k.contains(s))
}

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "-._~+/=".contains(c)
}

/// Replace `<scheme> <token>` (Bearer, Basic) by `<scheme> [REDACTED]`.
fn redact_schemes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let lower = text.to_ascii_lowercase();
    let mut i = 0;
    while i < text.len() {
        let hit = ["bearer ", "basic "]
            .iter()
            .find(|s| lower[i..].starts_with(*s) && (i == 0 || !lower[..i].ends_with(token_char)));
        if let Some(scheme) = hit {
            let start = i + scheme.len();
            let end = text[start..]
                .find(|c: char| !token_char(c))
                .map_or(text.len(), |n| start + n);
            out.push_str(&text[i..start]);
            if end > start {
                out.push_str(REDACTED);
            }
            i = end;
            continue;
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Replace the value after a sensitive key: `token=abc`, `password: abc`,
/// `"apiKey":"abc"`, `\"secret\": \"abc\"`.
fn redact_assignments(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut cuts: Vec<(usize, usize)> = vec![];
    for word in SENSITIVE {
        let mut from = 0;
        while let Some(n) = lower[from..].find(word) {
            let mut j = from + n + word.len();
            from = j;
            // The rest of the key: letters, digits, '_' and '-'.
            while j < text.len()
                && (text.as_bytes()[j].is_ascii_alphanumeric()
                    || b"_-".contains(&text.as_bytes()[j]))
            {
                j += 1;
            }
            let skip = |j: &mut usize, set: &[u8]| {
                while *j < text.len() && set.contains(&text.as_bytes()[*j]) {
                    *j += 1;
                }
            };
            skip(&mut j, b"\\\"' ");
            if j >= text.len() || !b"=:".contains(&text.as_bytes()[j]) {
                continue;
            }
            j += 1;
            skip(&mut j, b" \t");
            let quoted = j < text.len() && b"\\\"'".contains(&text.as_bytes()[j]);
            skip(&mut j, b"\\\"'");
            let start = j;
            while j < text.len() {
                let b = text.as_bytes()[j];
                let stop = if quoted {
                    b == b'"' || b == b'\'' || b == b'\\'
                } else {
                    b.is_ascii_whitespace() || b"&,;\"'}]".contains(&b)
                };
                if stop {
                    break;
                }
                j += 1;
            }
            let value = &lower[start..j];
            // `Authorization: Bearer x`: the scheme pass already took the token.
            if value == "bearer" || value == "basic" {
                continue;
            }
            if j > start && !text[start..].starts_with(REDACTED) {
                cuts.push((start, j));
            }
        }
    }
    if cuts.is_empty() {
        return text.to_owned();
    }
    cuts.sort();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (s, e) in cuts {
        if s < at {
            continue;
        }
        out.push_str(&text[at..s]);
        out.push_str(REDACTED);
        at = e;
    }
    out.push_str(&text[at..]);
    out
}

/// Remove known secret values and secret-shaped text.
pub fn redact(text: &str) -> String {
    let mut out = text.to_owned();
    {
        let known = SECRETS.lock().unwrap_or_else(|e| e.into_inner());
        for s in known.iter() {
            if out.contains(s.as_str()) {
                out = out.replace(s.as_str(), REDACTED);
            }
            let escaped = Zeroizing::new(serde_json::to_string(s.as_str()).unwrap_or_default());
            let inner = &escaped[1..escaped.len().saturating_sub(1).max(1)];
            if inner != s.as_str() && !inner.is_empty() && out.contains(inner) {
                out = out.replace(inner, REDACTED);
            }
        }
    }
    redact_assignments(&redact_schemes(&out))
}

/// Redact a JSON value in place: values under sensitive keys are replaced,
/// strings are passed through [`redact`].
pub fn redact_value(v: &mut Value) {
    match v {
        Value::String(s) => {
            let r = redact(s);
            if r != *s {
                *s = r;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(redact_value),
        Value::Object(o) => {
            for (k, val) in o.iter_mut() {
                if sensitive_key(k) && !val.is_null() && !val.is_boolean() {
                    *val = json!(REDACTED);
                } else {
                    redact_value(val);
                }
            }
        }
        _ => {}
    }
}

/// A size-rotated, owner-only log file.
struct Rotating {
    path: PathBuf,
    file: Option<File>,
    size: u64,
    max: u64,
    keep: usize,
}

fn open_private(path: &Path) -> std::io::Result<File> {
    let mut o = OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)
}

impl Rotating {
    fn new(path: PathBuf, max: u64, keep: usize) -> Self {
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Rotating {
            path,
            file: None,
            size,
            max,
            keep,
        }
    }
    fn rotate(&mut self) {
        self.file = None;
        let name = |n: usize| PathBuf::from(format!("{}.{n}", self.path.display()));
        let _ = std::fs::remove_file(name(self.keep));
        for n in (1..self.keep).rev() {
            let _ = std::fs::rename(name(n), name(n + 1));
        }
        let _ = std::fs::rename(&self.path, name(1));
        self.size = 0;
    }
    fn write_line(&mut self, line: &str) {
        let len = line.len() as u64 + 1;
        if self.size > 0 && self.size + len > self.max {
            self.rotate();
        }
        if self.file.is_none() {
            self.file = open_private(&self.path).ok();
        }
        if let Some(f) = &mut self.file {
            if writeln!(f, "{line}").is_ok() {
                self.size += len;
            }
        }
    }
}

#[derive(Default)]
struct Fields(Map<String, Value>);
impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0
            .insert(field.name().to_owned(), json!(format!("{value:?}")));
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), json!(value));
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name().to_owned(), json!(value));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().to_owned(), json!(value));
    }
    fn record_f64(&mut self, field: &Field, value: f64) {
        self.0.insert(field.name().to_owned(), json!(value));
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field.name().to_owned(), json!(value));
    }
}

struct JsonLayer {
    component: String,
    out: Mutex<Rotating>,
}

impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for JsonLayer {
    fn on_new_span(
        &self,
        attrs: &tracing::span::Attributes<'_>,
        id: &tracing::span::Id,
        ctx: Context<'_, S>,
    ) {
        let mut fields = Fields::default();
        attrs.record(&mut fields);
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(fields);
        }
    }
    fn on_record(
        &self,
        id: &tracing::span::Id,
        values: &tracing::span::Record<'_>,
        ctx: Context<'_, S>,
    ) {
        if let Some(span) = ctx.span(id) {
            if let Some(fields) = span.extensions_mut().get_mut::<Fields>() {
                values.record(fields);
            }
        }
    }
    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut line = Map::new();
        line.insert("ts".into(), json!(crate::now()));
        line.insert("level".into(), json!(event.metadata().level().as_str()));
        line.insert("target".into(), json!(event.metadata().target()));
        line.insert("component".into(), json!(self.component));
        line.insert("pid".into(), json!(std::process::id()));
        if let Some(scope) = ctx.event_scope(event) {
            let mut spans = vec![];
            for span in scope.from_root() {
                spans.push(span.name());
                if let Some(f) = span.extensions().get::<Fields>() {
                    for (k, v) in &f.0 {
                        line.insert(k.clone(), v.clone());
                    }
                }
            }
            line.insert("spans".into(), json!(spans));
        }
        let mut fields = Fields::default();
        event.record(&mut fields);
        line.extend(fields.0);
        let mut value = Value::Object(line);
        redact_value(&mut value);
        let text = redact(&value.to_string());
        self.out
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .write_line(&text);
    }
}

fn level() -> Level {
    match std::env::var("NODIN_LOG")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "error" => Level::ERROR,
        "warn" => Level::WARN,
        "debug" => Level::DEBUG,
        "trace" => Level::TRACE,
        _ => Level::INFO,
    }
}

static LOG_DIR: OnceLock<PathBuf> = OnceLock::new();

/// The log directory of a home.
pub fn log_dir(home: &Path) -> PathBuf {
    home.join("logs")
}

/// Install the process-wide JSON log writer and the crash-report hook.
/// Later calls (a second engine in the same process) do nothing.
pub fn init(home: &Path, component: &str) -> anyhow::Result<()> {
    if LOG_DIR.get().is_some() {
        return Ok(());
    }
    let dir = log_dir(home);
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    if LOG_DIR.set(dir.clone()).is_err() {
        return Ok(());
    }
    let layer = JsonLayer {
        component: component.to_owned(),
        out: Mutex::new(Rotating::new(
            dir.join(format!("{component}.log")),
            MAX_LOG_BYTES,
            KEEP_LOGS,
        )),
    };
    let filter = tracing_subscriber::filter::LevelFilter::from_level(level());
    // A host that already installed a subscriber keeps it.
    let _ = tracing_subscriber::registry()
        .with(layer.with_filter(filter))
        .try_init();
    let previous = std::panic::take_hook();
    let component = component.to_owned();
    std::panic::set_hook(Box::new(move |info| {
        crash_report(&dir, &component, info);
        previous(info);
    }));
    Ok(())
}

fn crash_report(dir: &Path, component: &str, info: &std::panic::PanicHookInfo<'_>) {
    let message = info
        .payload()
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".into());
    let mut report = json!({
        "ts": crate::now(),
        "component": component,
        "version": env!("CARGO_PKG_VERSION"),
        "pid": std::process::id(),
        "thread": std::thread::current().name().unwrap_or("unnamed"),
        "message": message,
        "location": info.location().map(|l| format!("{}:{}", l.file(), l.line())),
        "backtrace": std::backtrace::Backtrace::force_capture().to_string(),
    });
    redact_value(&mut report);
    let mut suffix = [0u8; 4];
    let _ = getrandom::fill(&mut suffix);
    let path = dir.join(format!(
        "crash-{}-{}-{}.json",
        crate::now() as u64,
        std::process::id(),
        hex::encode(suffix)
    ));
    if let Ok(mut f) = open_private(&path) {
        let _ = f.write_all(redact(&report.to_string()).as_bytes());
    }
    tracing::error!(target: "nodin::crash", report = %path.display(), "panic");
}

/// The last `lines` lines of a component's log (current file only).
pub fn tail(home: &Path, component: &str, lines: usize) -> anyhow::Result<Vec<Value>> {
    let path = log_dir(home).join(format!("{component}.log"));
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let all: Vec<&str> = text.lines().collect();
    Ok(all[all.len().saturating_sub(lines)..]
        .iter()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|_| json!({"raw": l})))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        assert_eq!(
            redact("Authorization: Bearer abc.def-123"),
            "Authorization: Bearer [REDACTED]"
        );
        assert_eq!(
            redact("header bearer xyz done"),
            "header bearer [REDACTED] done"
        );
        assert_eq!(redact("url?token=abc&x=1"), "url?token=[REDACTED]&x=1");
        assert_eq!(
            redact(r#"{"apiKey":"k1","n":1}"#),
            r#"{"apiKey":"[REDACTED]","n":1}"#
        );
        assert_eq!(
            redact(r#"{\"password\": \"p w\"}"#),
            r#"{\"password\": \"[REDACTED]\"}"#
        );
        assert_eq!(redact("nothing here"), "nothing here");
        // Idempotent: a second pass leaves redacted text alone.
        let once = redact(r#"{"u":"/x?token=abc","h":"Bearer t"}"#);
        assert_eq!(redact(&once), once);
        assert_eq!(
            once,
            r#"{"u":"/x?token=[REDACTED]","h":"Bearer [REDACTED]"}"#
        );
        assert_eq!(redact("the tokens are fine"), "the tokens are fine");
        assert_eq!(redact("née token: ü"), "née token: [REDACTED]");
    }

    #[test]
    fn known_secrets_and_values() {
        remember_secret("s3cr\"et-value");
        assert_eq!(redact("x s3cr\"et-value y"), "x [REDACTED] y");
        assert_eq!(redact(r#"x s3cr\"et-value y"#), "x [REDACTED] y");
        let mut v =
            json!({"a": ["s3cr\"et-value"], "clientSecret": 5, "ok": true, "has_token": false});
        redact_value(&mut v);
        assert_eq!(
            v,
            json!({"a": ["[REDACTED]"], "clientSecret": "[REDACTED]", "ok": true, "has_token": false})
        );
    }

    #[test]
    fn rotation_keeps_a_bounded_number_of_files() {
        let d = tempfile::tempdir().unwrap();
        let mut r = Rotating::new(d.path().join("c.log"), 100, 2);
        for i in 0..50 {
            r.write_line(&format!("line {i:04} ......................"));
        }
        let mut names: Vec<_> = std::fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["c.log", "c.log.1", "c.log.2"]);
        assert!(std::fs::metadata(d.path().join("c.log")).unwrap().len() <= 100);
    }
}
