//! The nodin expression language (ADR-007).
//!
//! **Language 1** is the original form and is kept exactly: a parameter string
//! that starts with `{{` and ends with `}}` is a dotted path into the
//! evaluation environment (numeric segments index arrays); anything missing is
//! `null`; nothing else is evaluated.
//!
//! **Language 2** is selected per workflow with `settings.expressionLanguage: 2`:
//! - `{{ expr }}` as the whole string yields the expression's typed value;
//! - `{{ … }}` inside a longer string is interpolated (strings verbatim, other
//!   values as JSON, `null` as an empty string); `\{{` is a literal `{{`;
//! - a placeholder that is a plain path (`input.items.0`, `nodes.my-node`)
//!   keeps the language-1 meaning, so dashes stay part of keys; write
//!   `a - b` with spaces, or brackets (`nodes["my-node"]`), for anything else;
//! - operators: `+ - * / %`, `== != < <= > >=`, `in`, `&& || !`, `??`,
//!   `cond ? a : b`, literals for numbers, strings, booleans, `null`, arrays
//!   and objects, and `.key`, `["key"]`, `[index]` access;
//! - a fixed library of pure functions ([`FUNCTIONS`]).
//!
//! There is no I/O, no clock, no randomness and no user-defined function:
//! the language cannot read files, reach the network or see credentials, and
//! the same expression on the same input always gives the same value.
//! Evaluation is bounded by a step budget, a wall-clock deadline, a nesting
//! depth and a maximum size for every string, array and object it builds.
//! Strict mode turns a missing path into an error instead of `null`.
use anyhow::{anyhow, bail, Result};
use serde_json::{Map, Number, Value};
use std::time::{Duration, Instant};

/// Highest expression-language version this engine evaluates.
pub const LATEST: u64 = 2;

/// The functions available in language 2, for documentation and tooling.
pub const FUNCTIONS: &[&str] = &[
    "abs",
    "avg",
    "boolean",
    "ceil",
    "coalesce",
    "contains",
    "endsWith",
    "first",
    "flatten",
    "floor",
    "get",
    "has",
    "isEmpty",
    "join",
    "keys",
    "last",
    "len",
    "lower",
    "max",
    "merge",
    "min",
    "number",
    "parseJson",
    "range",
    "replace",
    "reverse",
    "round",
    "slice",
    "sort",
    "split",
    "startsWith",
    "string",
    "sum",
    "toJson",
    "trim",
    "type",
    "unique",
    "upper",
    "values",
];

/// Evaluation limits and mode.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub language: u64,
    pub strict: bool,
    /// Work units per evaluation (one per syntax node, plus the size of the
    /// data a function touches).
    pub max_steps: u64,
    pub timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            language: 1,
            strict: false,
            max_steps: 100_000,
            timeout: Duration::from_millis(250),
        }
    }
}

impl Options {
    pub fn language(language: u64, strict: bool) -> Self {
        Self {
            language,
            strict,
            ..Self::default()
        }
    }
}

/// Longest expression source inside one placeholder.
pub const MAX_SOURCE: usize = 8 * 1024;
/// Deepest nesting of the syntax tree.
pub const MAX_DEPTH: usize = 64;
/// Largest string (bytes) or array/object (entries) an evaluation may build.
pub const MAX_STRING: usize = 1024 * 1024;
pub const MAX_ITEMS: usize = 100_000;

// ---------------------------------------------------------------- templates

/// Resolve every expression inside a parameter value.
pub fn resolve(value: &Value, env: &Value, opts: &Options) -> Result<Value> {
    if opts.language <= 1 {
        return Ok(legacy(value, env));
    }
    let mut budget = Budget::new(opts);
    resolve_v2(value, env, opts, &mut budget, 0)
}

fn resolve_v2(
    value: &Value,
    env: &Value,
    opts: &Options,
    budget: &mut Budget,
    depth: usize,
) -> Result<Value> {
    if depth > MAX_DEPTH {
        bail!("Parameters are nested too deeply")
    }
    Ok(match value {
        Value::String(s) if s.contains("{{") => template(s, env, opts, budget)?,
        Value::Array(a) => Value::Array(
            a.iter()
                .map(|v| resolve_v2(v, env, opts, budget, depth + 1))
                .collect::<Result<_>>()?,
        ),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, v)| Ok((k.clone(), resolve_v2(v, env, opts, budget, depth + 1)?)))
                .collect::<Result<_>>()?,
        ),
        _ => value.clone(),
    })
}

/// The original language-1 resolver, unchanged.
fn legacy(value: &Value, env: &Value) -> Value {
    match value {
        Value::String(s) if s.starts_with("{{") && s.ends_with("}}") => {
            let mut v = env;
            for key in s[2..s.len() - 2].trim().split('.') {
                v = if let Ok(i) = key.parse::<usize>() {
                    &v[i]
                } else {
                    &v[key]
                };
            }
            v.clone()
        }
        Value::Array(a) => Value::Array(a.iter().map(|v| legacy(v, env)).collect()),
        Value::Object(o) => {
            Value::Object(o.iter().map(|(k, v)| (k.clone(), legacy(v, env))).collect())
        }
        _ => value.clone(),
    }
}

/// A piece of a template string.
enum Piece {
    Text(String),
    Expr(Expr),
}

/// Split a language-2 template into text and parsed placeholders.
fn parse_template(s: &str) -> Result<Vec<Piece>> {
    let chars: Vec<char> = s.chars().collect();
    let mut pieces = vec![];
    let mut text = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && chars.get(i + 1) == Some(&'{') && chars.get(i + 2) == Some(&'{') {
            text.push_str("{{");
            i += 3;
            continue;
        }
        if chars[i] == '{' && chars.get(i + 1) == Some(&'{') {
            if !text.is_empty() {
                pieces.push(Piece::Text(std::mem::take(&mut text)));
            }
            let mut parser = Parser::new(&chars, i + 2);
            let expr = parser.placeholder()?;
            i = parser.pos;
            pieces.push(Piece::Expr(expr));
            continue;
        }
        text.push(chars[i]);
        i += 1;
    }
    if !text.is_empty() {
        pieces.push(Piece::Text(text));
    }
    Ok(pieces)
}

fn template(s: &str, env: &Value, opts: &Options, budget: &mut Budget) -> Result<Value> {
    let pieces = parse_template(s).map_err(|e| anyhow!("Invalid expression in {s:?}: {e}"))?;
    if let [Piece::Expr(e)] = pieces.as_slice() {
        return eval(e, env, opts, budget, 0);
    }
    let mut out = String::new();
    for piece in &pieces {
        match piece {
            Piece::Text(t) => out.push_str(t),
            Piece::Expr(e) => match eval(e, env, opts, budget, 0)? {
                Value::Null => {}
                Value::String(v) => out.push_str(&v),
                v => out.push_str(&v.to_string()),
            },
        }
        if out.len() > MAX_STRING {
            bail!("Interpolated string exceeds {MAX_STRING} bytes")
        }
    }
    Ok(Value::String(out))
}

/// Check the syntax of every language-2 expression in a parameter value.
pub fn check_syntax(value: &Value) -> Result<()> {
    match value {
        Value::String(s) if s.contains("{{") => {
            parse_template(s).map_err(|e| anyhow!("Invalid expression in {s:?}: {e}"))?;
        }
        Value::Array(a) => a.iter().try_for_each(check_syntax)?,
        Value::Object(o) => o.values().try_for_each(check_syntax)?,
        _ => {}
    }
    Ok(())
}

/// Evaluate a bare expression (no `{{ }}`), as `n3n expr eval` does.
pub fn evaluate(source: &str, env: &Value, opts: &Options) -> Result<Value> {
    if opts.language <= 1 {
        return Ok(legacy(&Value::String(format!("{{{{{source}}}}}")), env));
    }
    let chars: Vec<char> = source.chars().collect();
    let mut parser = Parser::new(&chars, 0);
    let expr = parser.whole()?;
    let mut budget = Budget::new(opts);
    eval(&expr, env, opts, &mut budget, 0)
}

// ------------------------------------------------------------------ parsing

#[derive(Debug, Clone)]
enum Expr {
    Lit(Value),
    /// A root name: `input`, `nodes`, `vars`, ...
    Root(String),
    /// A plain legacy-style path: root plus keys (numeric keys index arrays).
    Path(Vec<String>),
    Member(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Unary(char, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    Array(Vec<Expr>),
    Object(Vec<(String, Expr)>),
}

struct Parser<'a> {
    chars: &'a [char],
    pos: usize,
    start: usize,
    depth: usize,
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == '$'
}
fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$'
}

impl<'a> Parser<'a> {
    fn new(chars: &'a [char], pos: usize) -> Self {
        Self {
            chars,
            pos,
            start: pos,
            depth: 0,
        }
    }
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }
    fn at(&self, s: &str) -> bool {
        s.chars()
            .enumerate()
            .all(|(i, c)| self.chars.get(self.pos + i) == Some(&c))
    }
    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }
    fn eat(&mut self, s: &str) -> bool {
        self.skip_ws();
        if self.at(s) {
            self.pos += s.chars().count();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> Result<()> {
        if self.eat(s) {
            Ok(())
        } else {
            bail!("expected '{s}' at position {}", self.pos - self.start)
        }
    }
    fn check_len(&self) -> Result<()> {
        if self.pos - self.start > MAX_SOURCE {
            bail!("expression longer than {MAX_SOURCE} characters")
        }
        Ok(())
    }

    /// Parse the inside of `{{ … }}` (after the opening braces), consuming the
    /// closing `}}`.
    fn placeholder(&mut self) -> Result<Expr> {
        let body_start = self.pos;
        // Find the closing braces of a plain path first: plain paths keep their
        // language-1 meaning, dashes included.
        if let Some(path) = self.plain_path() {
            return Ok(path);
        }
        self.pos = body_start;
        let expr = self.expr()?;
        self.skip_ws();
        if !self.at("}}") {
            bail!("expected '}}}}' to close the expression")
        }
        self.pos += 2;
        Ok(expr)
    }

    /// `root(.segment)*` made of `[A-Za-z0-9_$-]`, followed by `}}`.
    fn plain_path(&mut self) -> Option<Expr> {
        let start = self.pos;
        let mut end = start;
        while end < self.chars.len()
            && !(self.chars[end] == '}' && self.chars.get(end + 1) == Some(&'}'))
        {
            end += 1;
        }
        if end >= self.chars.len() || end - start > MAX_SOURCE {
            return None;
        }
        let body: String = self.chars[start..end].iter().collect();
        let body = body.trim();
        let segments: Vec<&str> = body.split('.').collect();
        let valid = !body.is_empty()
            && segments[0].chars().next().is_some_and(is_ident_start)
            && segments
                .iter()
                .all(|s| !s.is_empty() && s.chars().all(|c| is_ident(c) || c == '-'))
            && !matches!(segments[0], "true" | "false" | "null");
        if !valid {
            return None;
        }
        self.pos = end + 2;
        Some(Expr::Path(segments.iter().map(|s| s.to_string()).collect()))
    }

    /// A whole bare expression (the CLI form).
    fn whole(&mut self) -> Result<Expr> {
        let e = self.expr()?;
        self.skip_ws();
        if self.pos < self.chars.len() {
            bail!(
                "unexpected '{}' at position {}",
                self.chars[self.pos],
                self.pos
            )
        }
        Ok(e)
    }

    fn expr(&mut self) -> Result<Expr> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            bail!("expression nested deeper than {MAX_DEPTH} levels")
        }
        self.check_len()?;
        let e = self.ternary();
        self.depth -= 1;
        e
    }
    fn ternary(&mut self) -> Result<Expr> {
        let cond = self.coalesce()?;
        self.skip_ws();
        if self.at("?") && !self.at("??") {
            self.pos += 1;
            let a = self.expr()?;
            self.expect(":")?;
            let b = self.expr()?;
            return Ok(Expr::Ternary(Box::new(cond), Box::new(a), Box::new(b)));
        }
        Ok(cond)
    }
    fn binary_level(
        &mut self,
        ops: &[&'static str],
        next: fn(&mut Self) -> Result<Expr>,
    ) -> Result<Expr> {
        let mut left = next(self)?;
        loop {
            self.skip_ws();
            let Some(op) = ops.iter().find(|op| {
                self.at(op)
                    // `in` must be a whole word; `<` must not swallow `<=` etc.
                    && !(**op == "in" && self.chars.get(self.pos + 2).is_some_and(|c| is_ident(*c)))
            }) else {
                return Ok(left);
            };
            self.pos += op.len();
            self.depth += 1;
            if self.depth > MAX_DEPTH {
                bail!("expression nested deeper than {MAX_DEPTH} levels")
            }
            let right = next(self)?;
            self.depth -= 1;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
    }
    fn coalesce(&mut self) -> Result<Expr> {
        self.binary_level(&["??"], Self::or)
    }
    fn or(&mut self) -> Result<Expr> {
        self.binary_level(&["||"], Self::and)
    }
    fn and(&mut self) -> Result<Expr> {
        self.binary_level(&["&&"], Self::equality)
    }
    fn equality(&mut self) -> Result<Expr> {
        self.binary_level(&["==", "!="], Self::comparison)
    }
    fn comparison(&mut self) -> Result<Expr> {
        self.binary_level(&["<=", ">=", "<", ">", "in"], Self::additive)
    }
    fn additive(&mut self) -> Result<Expr> {
        self.binary_level(&["+", "-"], Self::multiplicative)
    }
    fn multiplicative(&mut self) -> Result<Expr> {
        self.binary_level(&["*", "/", "%"], Self::unary)
    }
    fn unary(&mut self) -> Result<Expr> {
        self.skip_ws();
        for op in ['!', '-'] {
            if self.peek() == Some(op) && !(op == '!' && self.at("!=")) {
                self.pos += 1;
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    bail!("expression nested deeper than {MAX_DEPTH} levels")
                }
                let e = self.unary()?;
                self.depth -= 1;
                return Ok(Expr::Unary(op, Box::new(e)));
            }
        }
        self.postfix()
    }
    fn postfix(&mut self) -> Result<Expr> {
        let mut e = self.primary()?;
        loop {
            self.check_len()?;
            self.skip_ws();
            if self.at(".") && !self.at("..") {
                self.pos += 1;
                self.skip_ws();
                let key = self.segment()?;
                e = Expr::Member(Box::new(e), key);
            } else if self.at("[") {
                self.pos += 1;
                let index = self.expr()?;
                self.expect("]")?;
                e = Expr::Index(Box::new(e), Box::new(index));
            } else {
                return Ok(e);
            }
        }
    }
    /// A member name after `.`: an identifier or a non-negative integer.
    fn segment(&mut self) -> Result<String> {
        let start = self.pos;
        while self.peek().is_some_and(is_ident) {
            self.pos += 1;
        }
        if self.pos == start {
            bail!(
                "expected a name after '.' at position {}",
                self.pos - self.start
            )
        }
        Ok(self.chars[start..self.pos].iter().collect())
    }
    fn primary(&mut self) -> Result<Expr> {
        self.skip_ws();
        let Some(c) = self.peek() else {
            bail!("unexpected end of expression")
        };
        if c == '(' {
            self.pos += 1;
            let e = self.expr()?;
            self.expect(")")?;
            return Ok(e);
        }
        if c == '"' || c == '\'' {
            return self.string(c);
        }
        if c.is_ascii_digit() {
            return self.number();
        }
        if c == '[' {
            self.pos += 1;
            let mut items = vec![];
            if !self.eat("]") {
                loop {
                    items.push(self.expr()?);
                    if items.len() > MAX_ITEMS {
                        bail!("array literal too long")
                    }
                    if self.eat("]") {
                        break;
                    }
                    self.expect(",")?;
                }
            }
            return Ok(Expr::Array(items));
        }
        if c == '{' {
            self.pos += 1;
            let mut fields = vec![];
            if !self.eat("}") {
                loop {
                    self.skip_ws();
                    let key = match self.peek() {
                        Some(q @ ('"' | '\'')) => match self.string(q)? {
                            Expr::Lit(Value::String(s)) => s,
                            _ => unreachable!(),
                        },
                        _ => self.segment()?,
                    };
                    self.expect(":")?;
                    fields.push((key, self.expr()?));
                    if self.eat("}") {
                        break;
                    }
                    self.expect(",")?;
                }
            }
            return Ok(Expr::Object(fields));
        }
        if is_ident_start(c) {
            let name = self.segment()?;
            match name.as_str() {
                "true" => return Ok(Expr::Lit(Value::Bool(true))),
                "false" => return Ok(Expr::Lit(Value::Bool(false))),
                "null" => return Ok(Expr::Lit(Value::Null)),
                _ => {}
            }
            self.skip_ws();
            if self.at("(") {
                if !FUNCTIONS.contains(&name.as_str()) {
                    bail!("unknown function '{name}'")
                }
                self.pos += 1;
                let mut args = vec![];
                if !self.eat(")") {
                    loop {
                        args.push(self.expr()?);
                        if args.len() > 16 {
                            bail!("too many arguments to '{name}'")
                        }
                        if self.eat(")") {
                            break;
                        }
                        self.expect(",")?;
                    }
                }
                return Ok(Expr::Call(name, args));
            }
            return Ok(Expr::Root(name));
        }
        bail!("unexpected '{c}' at position {}", self.pos - self.start)
    }
    fn string(&mut self, quote: char) -> Result<Expr> {
        self.pos += 1;
        let mut s = String::new();
        loop {
            let Some(c) = self.peek() else {
                bail!("unterminated string")
            };
            self.pos += 1;
            if c == quote {
                break;
            }
            if c == '\\' {
                let Some(n) = self.peek() else {
                    bail!("unterminated string")
                };
                self.pos += 1;
                s.push(match n {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => other,
                });
            } else {
                s.push(c);
            }
            if s.len() > MAX_SOURCE {
                bail!("string literal too long")
            }
        }
        Ok(Expr::Lit(Value::String(s)))
    }
    fn number(&mut self) -> Result<Expr> {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.peek() == Some('.')
            && self
                .chars
                .get(self.pos + 1)
                .is_some_and(|c| c.is_ascii_digit())
        {
            self.pos += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            let save = self.pos;
            self.pos += 1;
            if matches!(self.peek(), Some('+' | '-')) {
                self.pos += 1;
            }
            if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.pos += 1;
                }
            } else {
                self.pos = save;
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        let n: f64 = text.parse().map_err(|_| anyhow!("invalid number {text}"))?;
        Ok(Expr::Lit(num(n)?))
    }
}

// --------------------------------------------------------------- evaluation

struct Budget {
    steps: u64,
    /// Step count at the last clock read.
    checked: u64,
    max: u64,
    deadline: Instant,
    timeout: Duration,
}

impl Budget {
    fn new(opts: &Options) -> Self {
        Self {
            steps: 0,
            checked: 0,
            max: opts.max_steps,
            deadline: Instant::now() + opts.timeout,
            timeout: opts.timeout,
        }
    }
    fn spend(&mut self, n: u64) -> Result<()> {
        self.steps = self.steps.saturating_add(n.max(1));
        if self.steps > self.max {
            bail!("Expression exceeded its step limit ({})", self.max)
        }
        // Read the clock at least every 64 work units (increments are uneven).
        if self.steps - self.checked >= 64 {
            self.checked = self.steps;
            if Instant::now() > self.deadline {
                bail!(
                    "Expression exceeded its time limit ({} ms)",
                    self.timeout.as_millis()
                )
            }
        }
        Ok(())
    }
}

fn num(n: f64) -> Result<Value> {
    if !n.is_finite() {
        bail!("Arithmetic result is not a finite number")
    }
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        return Ok(Value::Number(Number::from(n as i64)));
    }
    Number::from_f64(n)
        .map(Value::Number)
        .ok_or_else(|| anyhow!("Arithmetic result is not a finite number"))
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn stringify(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn size(v: &Value) -> u64 {
    match v {
        Value::String(s) => s.len() as u64 / 16 + 1,
        Value::Array(a) => a.len() as u64 + 1,
        Value::Object(o) => o.len() as u64 + 1,
        _ => 1,
    }
}

fn check_size(v: &Value) -> Result<()> {
    match v {
        Value::String(s) if s.len() > MAX_STRING => bail!("String exceeds {MAX_STRING} bytes"),
        Value::Array(a) if a.len() > MAX_ITEMS => bail!("Array exceeds {MAX_ITEMS} items"),
        Value::Object(o) if o.len() > MAX_ITEMS => bail!("Object exceeds {MAX_ITEMS} keys"),
        _ => Ok(()),
    }
}

/// Look up `key` in `v`: object keys, or array indexes for integer keys.
fn member(v: &Value, key: &str) -> Option<Value> {
    match v {
        Value::Object(o) => o.get(key).cloned(),
        Value::Array(a) => key.parse::<usize>().ok().and_then(|i| a.get(i).cloned()),
        _ => None,
    }
}

fn missing(opts: &Options, what: &str) -> Result<Value> {
    if opts.strict {
        bail!("Missing value: {what}")
    }
    Ok(Value::Null)
}

fn eval(e: &Expr, env: &Value, opts: &Options, b: &mut Budget, depth: usize) -> Result<Value> {
    b.spend(1)?;
    if depth > MAX_DEPTH * 2 {
        bail!("Expression nested too deeply")
    }
    let d = depth + 1;
    let v = match e {
        Expr::Lit(v) => v.clone(),
        Expr::Root(name) => match env.get(name) {
            Some(v) => v.clone(),
            None => return missing(opts, name),
        },
        Expr::Path(segments) => {
            let mut v = env.clone();
            for (i, key) in segments.iter().enumerate() {
                b.spend(1)?;
                v = match member(&v, key) {
                    Some(next) => next,
                    None => return missing(opts, &segments[..=i].join(".")),
                };
            }
            v
        }
        Expr::Member(base, key) => {
            let base = eval(base, env, opts, b, d)?;
            match member(&base, key) {
                Some(v) => v,
                None => return missing(opts, key),
            }
        }
        Expr::Index(base, index) => {
            let base = eval(base, env, opts, b, d)?;
            let index = eval(index, env, opts, b, d)?;
            let found = match (&base, &index) {
                (Value::Array(a), Value::Number(n)) => n.as_f64().and_then(|f| {
                    if f.fract() != 0.0 {
                        return None;
                    }
                    let i = if f < 0.0 { a.len() as f64 + f } else { f };
                    (i >= 0.0).then(|| a.get(i as usize).cloned()).flatten()
                }),
                (Value::Object(o), Value::String(k)) => o.get(k).cloned(),
                (Value::Object(o), Value::Number(n)) => o.get(&n.to_string()).cloned(),
                (Value::String(s), Value::Number(n)) => n
                    .as_u64()
                    .and_then(|i| s.chars().nth(i as usize))
                    .map(|c| Value::String(c.to_string())),
                _ => None,
            };
            match found {
                Some(v) => v,
                None => return missing(opts, &format!("[{index}]")),
            }
        }
        Expr::Unary('!', x) => Value::Bool(!truthy(&eval(x, env, opts, b, d)?)),
        Expr::Unary(_, x) => match eval(x, env, opts, b, d)? {
            Value::Number(n) => num(-n.as_f64().unwrap_or(0.0))?,
            other => bail!("Cannot negate {}", type_name(&other)),
        },
        Expr::Ternary(c, x, y) => {
            if truthy(&eval(c, env, opts, b, d)?) {
                eval(x, env, opts, b, d)?
            } else {
                eval(y, env, opts, b, d)?
            }
        }
        Expr::Binary(op, l, r) => binary(op, l, r, env, opts, b, d)?,
        Expr::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(eval(item, env, opts, b, d)?);
            }
            Value::Array(out)
        }
        Expr::Object(fields) => {
            let mut out = Map::new();
            for (k, v) in fields {
                out.insert(k.clone(), eval(v, env, opts, b, d)?);
            }
            Value::Object(out)
        }
        Expr::Call(name, args) => {
            let mut values = Vec::with_capacity(args.len());
            for a in args {
                values.push(eval(a, env, opts, b, d)?);
            }
            for v in &values {
                b.spend(size(v))?;
            }
            call(name, values, b)?
        }
    };
    check_size(&v)?;
    Ok(v)
}

fn compare(l: &Value, r: &Value) -> Result<std::cmp::Ordering> {
    match (l, r) {
        (Value::Number(a), Value::Number(b)) => a
            .as_f64()
            .unwrap_or(0.0)
            .partial_cmp(&b.as_f64().unwrap_or(0.0))
            .ok_or_else(|| anyhow!("Cannot compare numbers")),
        (Value::String(a), Value::String(b)) => Ok(a.cmp(b)),
        _ => bail!("Cannot compare {} with {}", type_name(l), type_name(r)),
    }
}

fn binary(
    op: &str,
    l: &Expr,
    r: &Expr,
    env: &Value,
    opts: &Options,
    b: &mut Budget,
    d: usize,
) -> Result<Value> {
    // Short-circuit operators evaluate the right side only when needed.
    match op {
        "&&" => {
            let left = eval(l, env, opts, b, d)?;
            return Ok(Value::Bool(
                truthy(&left) && truthy(&eval(r, env, opts, b, d)?),
            ));
        }
        "||" => {
            let left = eval(l, env, opts, b, d)?;
            return Ok(Value::Bool(
                truthy(&left) || truthy(&eval(r, env, opts, b, d)?),
            ));
        }
        "??" => {
            // A missing left side counts as null even in strict mode.
            let left = eval(
                l,
                env,
                &Options {
                    strict: false,
                    ..*opts
                },
                b,
                d,
            )?;
            return if left.is_null() {
                eval(r, env, opts, b, d)
            } else {
                Ok(left)
            };
        }
        _ => {}
    }
    let left = eval(l, env, opts, b, d)?;
    let right = eval(r, env, opts, b, d)?;
    b.spend(size(&left) + size(&right))?;
    Ok(match op {
        "==" => Value::Bool(equal(&left, &right)),
        "!=" => Value::Bool(!equal(&left, &right)),
        "<" => Value::Bool(compare(&left, &right)?.is_lt()),
        "<=" => Value::Bool(compare(&left, &right)?.is_le()),
        ">" => Value::Bool(compare(&left, &right)?.is_gt()),
        ">=" => Value::Bool(compare(&left, &right)?.is_ge()),
        "in" => Value::Bool(contains(&right, &left)?),
        "+" => match (&left, &right) {
            (Value::Number(a), Value::Number(c)) => {
                num(a.as_f64().unwrap_or(0.0) + c.as_f64().unwrap_or(0.0))?
            }
            (Value::Array(a), Value::Array(c)) => {
                if a.len() + c.len() > MAX_ITEMS {
                    bail!("Array exceeds {MAX_ITEMS} items")
                }
                Value::Array(a.iter().chain(c).cloned().collect())
            }
            (Value::String(_), _) | (_, Value::String(_)) => {
                let (a, c) = (stringify(&left), stringify(&right));
                if a.len() + c.len() > MAX_STRING {
                    bail!("String exceeds {MAX_STRING} bytes")
                }
                Value::String(a + &c)
            }
            _ => bail!("Cannot add {} and {}", type_name(&left), type_name(&right)),
        },
        "-" | "*" | "/" | "%" => {
            let (Some(a), Some(c)) = (left.as_f64(), right.as_f64()) else {
                bail!(
                    "Operator '{op}' needs numbers, not {} and {}",
                    type_name(&left),
                    type_name(&right)
                )
            };
            if (op == "/" || op == "%") && c == 0.0 {
                bail!("Division by zero")
            }
            num(match op {
                "-" => a - c,
                "*" => a * c,
                "/" => a / c,
                _ => a % c,
            })?
        }
        _ => bail!("Unknown operator {op}"),
    })
}

/// Equality with numbers compared by value (1 == 1.0).
fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

fn contains(haystack: &Value, needle: &Value) -> Result<bool> {
    Ok(match haystack {
        Value::Array(a) => a.iter().any(|v| equal(v, needle)),
        Value::Object(o) => needle.as_str().is_some_and(|k| o.contains_key(k)),
        Value::String(s) => s.contains(&stringify(needle)),
        Value::Null => false,
        other => bail!("Cannot search in {}", type_name(other)),
    })
}

fn arity(name: &str, args: &[Value], min: usize, max: usize) -> Result<()> {
    if args.len() < min || args.len() > max {
        if min == max {
            bail!("{name}() takes {min} argument(s), got {}", args.len())
        }
        bail!(
            "{name}() takes {min} to {max} arguments, got {}",
            args.len()
        )
    }
    Ok(())
}

fn want_str<'v>(name: &str, v: &'v Value) -> Result<&'v str> {
    v.as_str()
        .ok_or_else(|| anyhow!("{name}() needs a string, not {}", type_name(v)))
}
fn want_num(name: &str, v: &Value) -> Result<f64> {
    v.as_f64()
        .ok_or_else(|| anyhow!("{name}() needs a number, not {}", type_name(v)))
}
fn want_arr<'v>(name: &str, v: &'v Value) -> Result<&'v Vec<Value>> {
    v.as_array()
        .ok_or_else(|| anyhow!("{name}() needs an array, not {}", type_name(v)))
}
fn numbers(name: &str, args: &[Value]) -> Result<Vec<f64>> {
    let list: Vec<&Value> = match args {
        [Value::Array(a)] => a.iter().collect(),
        _ => args.iter().collect(),
    };
    list.iter().map(|v| want_num(name, v)).collect()
}
fn sort_key(a: &Value, b: &Value) -> std::cmp::Ordering {
    compare(a, b).unwrap_or_else(|_| type_name(a).cmp(type_name(b)))
}

fn call(name: &str, args: Vec<Value>, b: &mut Budget) -> Result<Value> {
    let a = &args;
    Ok(match name {
        "len" => {
            arity(name, a, 1, 1)?;
            match &a[0] {
                Value::String(s) => Value::from(s.chars().count()),
                Value::Array(x) => Value::from(x.len()),
                Value::Object(o) => Value::from(o.len()),
                Value::Null => Value::from(0),
                other => bail!(
                    "len() needs a string, array or object, not {}",
                    type_name(other)
                ),
            }
        }
        "lower" => {
            arity(name, a, 1, 1)?;
            Value::String(want_str(name, &a[0])?.to_lowercase())
        }
        "upper" => {
            arity(name, a, 1, 1)?;
            Value::String(want_str(name, &a[0])?.to_uppercase())
        }
        "trim" => {
            arity(name, a, 1, 1)?;
            Value::String(want_str(name, &a[0])?.trim().to_string())
        }
        "contains" => {
            arity(name, a, 2, 2)?;
            Value::Bool(contains(&a[0], &a[1])?)
        }
        "startsWith" => {
            arity(name, a, 2, 2)?;
            Value::Bool(want_str(name, &a[0])?.starts_with(want_str(name, &a[1])?))
        }
        "endsWith" => {
            arity(name, a, 2, 2)?;
            Value::Bool(want_str(name, &a[0])?.ends_with(want_str(name, &a[1])?))
        }
        "split" => {
            arity(name, a, 2, 2)?;
            let (s, sep) = (want_str(name, &a[0])?, want_str(name, &a[1])?);
            let parts: Vec<Value> = if sep.is_empty() {
                s.chars().map(|c| Value::String(c.to_string())).collect()
            } else {
                s.split(sep).map(|p| Value::String(p.to_string())).collect()
            };
            Value::Array(parts)
        }
        "join" => {
            arity(name, a, 1, 2)?;
            let sep = match a.get(1) {
                Some(v) => want_str(name, v)?,
                None => ",",
            };
            let parts: Vec<String> = want_arr(name, &a[0])?.iter().map(stringify).collect();
            let joined = parts.join(sep);
            if joined.len() > MAX_STRING {
                bail!("String exceeds {MAX_STRING} bytes")
            }
            Value::String(joined)
        }
        "replace" => {
            arity(name, a, 3, 3)?;
            let (s, from, to) = (
                want_str(name, &a[0])?,
                want_str(name, &a[1])?,
                want_str(name, &a[2])?,
            );
            if from.is_empty() {
                bail!("replace() needs a non-empty search string")
            }
            let count = s.matches(from).count();
            if s.len() + count.saturating_mul(to.len()) > MAX_STRING {
                bail!("String exceeds {MAX_STRING} bytes")
            }
            b.spend(count as u64)?;
            Value::String(s.replace(from, to))
        }
        "slice" => {
            arity(name, a, 2, 3)?;
            let bound = |v: &Value, len: usize| -> Result<usize> {
                let i = want_num(name, v)?;
                if i.fract() != 0.0 {
                    bail!("slice() needs whole numbers")
                }
                let i = if i < 0.0 { len as f64 + i } else { i };
                Ok(i.clamp(0.0, len as f64) as usize)
            };
            match &a[0] {
                Value::String(s) => {
                    let chars: Vec<char> = s.chars().collect();
                    let start = bound(&a[1], chars.len())?;
                    let end = match a.get(2) {
                        Some(v) => bound(v, chars.len())?,
                        None => chars.len(),
                    };
                    Value::String(chars[start..end.max(start)].iter().collect())
                }
                Value::Array(x) => {
                    let start = bound(&a[1], x.len())?;
                    let end = match a.get(2) {
                        Some(v) => bound(v, x.len())?,
                        None => x.len(),
                    };
                    Value::Array(x[start..end.max(start)].to_vec())
                }
                other => bail!("slice() needs a string or array, not {}", type_name(other)),
            }
        }
        "number" => {
            arity(name, a, 1, 1)?;
            match &a[0] {
                Value::Number(_) => a[0].clone(),
                Value::Bool(x) => Value::from(*x as i64),
                Value::String(s) => num(s
                    .trim()
                    .parse::<f64>()
                    .map_err(|_| anyhow!("number() cannot convert {s:?}"))?)?,
                other => bail!("number() cannot convert {}", type_name(other)),
            }
        }
        "string" => {
            arity(name, a, 1, 1)?;
            Value::String(stringify(&a[0]))
        }
        "boolean" => {
            arity(name, a, 1, 1)?;
            Value::Bool(truthy(&a[0]))
        }
        "round" => {
            arity(name, a, 1, 2)?;
            let x = want_num(name, &a[0])?;
            let digits = match a.get(1) {
                Some(v) => want_num(name, v)?.clamp(0.0, 12.0) as i32,
                None => 0,
            };
            let f = 10f64.powi(digits);
            num((x * f).round() / f)?
        }
        "floor" => {
            arity(name, a, 1, 1)?;
            num(want_num(name, &a[0])?.floor())?
        }
        "ceil" => {
            arity(name, a, 1, 1)?;
            num(want_num(name, &a[0])?.ceil())?
        }
        "abs" => {
            arity(name, a, 1, 1)?;
            num(want_num(name, &a[0])?.abs())?
        }
        "min" | "max" | "sum" | "avg" => {
            arity(name, a, 1, 16)?;
            let n = numbers(name, a)?;
            match name {
                "sum" => num(n.iter().sum())?,
                _ if n.is_empty() => Value::Null,
                "avg" => num(n.iter().sum::<f64>() / n.len() as f64)?,
                "min" => num(n.iter().cloned().fold(f64::INFINITY, f64::min))?,
                _ => num(n.iter().cloned().fold(f64::NEG_INFINITY, f64::max))?,
            }
        }
        "keys" => {
            arity(name, a, 1, 1)?;
            match &a[0] {
                Value::Object(o) => {
                    Value::Array(o.keys().map(|k| Value::String(k.clone())).collect())
                }
                other => bail!("keys() needs an object, not {}", type_name(other)),
            }
        }
        "values" => {
            arity(name, a, 1, 1)?;
            match &a[0] {
                Value::Object(o) => Value::Array(o.values().cloned().collect()),
                other => bail!("values() needs an object, not {}", type_name(other)),
            }
        }
        "has" => {
            arity(name, a, 2, 2)?;
            Value::Bool(member(&a[0], &stringify(&a[1])).is_some())
        }
        "get" => {
            arity(name, a, 2, 3)?;
            let mut v = Some(a[0].clone());
            for key in want_str(name, &a[1])?.split('.') {
                b.spend(1)?;
                v = v.and_then(|v| member(&v, key));
            }
            v.unwrap_or_else(|| a.get(2).cloned().unwrap_or(Value::Null))
        }
        "type" => {
            arity(name, a, 1, 1)?;
            Value::String(type_name(&a[0]).into())
        }
        "first" | "last" => {
            arity(name, a, 1, 1)?;
            let x = want_arr(name, &a[0])?;
            (if name == "first" { x.first() } else { x.last() })
                .cloned()
                .unwrap_or(Value::Null)
        }
        "sort" => {
            arity(name, a, 1, 1)?;
            let mut x = want_arr(name, &a[0])?.clone();
            let n = x.len() as u64;
            b.spend(n.saturating_mul(64 - n.leading_zeros() as u64))?;
            x.sort_by(sort_key);
            Value::Array(x)
        }
        "reverse" => {
            arity(name, a, 1, 1)?;
            match &a[0] {
                Value::Array(x) => Value::Array(x.iter().rev().cloned().collect()),
                Value::String(s) => Value::String(s.chars().rev().collect()),
                other => bail!(
                    "reverse() needs a string or array, not {}",
                    type_name(other)
                ),
            }
        }
        "unique" => {
            arity(name, a, 1, 1)?;
            let x = want_arr(name, &a[0])?;
            b.spend((x.len() as u64).saturating_mul(x.len() as u64) / 8)?;
            let mut out: Vec<Value> = vec![];
            for v in x {
                if !out.iter().any(|o| equal(o, v)) {
                    out.push(v.clone());
                }
            }
            Value::Array(out)
        }
        "flatten" => {
            arity(name, a, 1, 1)?;
            let mut out = vec![];
            for v in want_arr(name, &a[0])? {
                match v {
                    Value::Array(inner) => out.extend(inner.iter().cloned()),
                    other => out.push(other.clone()),
                }
                if out.len() > MAX_ITEMS {
                    bail!("Array exceeds {MAX_ITEMS} items")
                }
            }
            Value::Array(out)
        }
        "range" => {
            arity(name, a, 1, 2)?;
            let (start, end) = match a.as_slice() {
                [n] => (0.0, want_num(name, n)?),
                [s, e] => (want_num(name, s)?, want_num(name, e)?),
                _ => unreachable!(),
            };
            if start.fract() != 0.0 || end.fract() != 0.0 {
                bail!("range() needs whole numbers")
            }
            if end - start > MAX_ITEMS as f64 {
                bail!("range() is limited to {MAX_ITEMS} items")
            }
            b.spend((end - start).max(0.0) as u64)?;
            Value::Array(((start as i64)..(end as i64)).map(Value::from).collect())
        }
        "toJson" => {
            arity(name, a, 1, 1)?;
            let s = a[0].to_string();
            if s.len() > MAX_STRING {
                bail!("String exceeds {MAX_STRING} bytes")
            }
            Value::String(s)
        }
        "parseJson" => {
            arity(name, a, 1, 1)?;
            let s = want_str(name, &a[0])?;
            b.spend(s.len() as u64 / 16)?;
            serde_json::from_str(s).map_err(|e| anyhow!("parseJson(): {e}"))?
        }
        "coalesce" => a
            .iter()
            .find(|v| !v.is_null())
            .cloned()
            .unwrap_or(Value::Null),
        "isEmpty" => {
            arity(name, a, 1, 1)?;
            Value::Bool(!truthy(&a[0]) && !matches!(a[0], Value::Bool(_) | Value::Number(_)))
        }
        "merge" => {
            arity(name, a, 1, 16)?;
            let mut out = Map::new();
            for v in a {
                match v {
                    Value::Object(o) => out.extend(o.iter().map(|(k, v)| (k.clone(), v.clone()))),
                    Value::Null => {}
                    other => bail!("merge() needs objects, not {}", type_name(other)),
                }
            }
            Value::Object(out)
        }
        other => bail!("unknown function '{other}'"),
    })
}
