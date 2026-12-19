//! Control-flow nodes (Milestone D): conditions with operators and groups,
//! switch, merge modes, loops, sub-workflows, waits and run variables.
//!
//! Conditions, switch and merge are pure handlers. Loops, sub-workflows, waits
//! and variables change the run itself, so the executor owns them
//! (`executor.rs`); their handlers only exist to fail loudly if called
//! directly.
use super::*;
use registry::{permanent, Flow, FnHandler, NodeContext, NodeDescriptor, NodeFuture};

/// Operators of a condition, in the order the editor offers them.
pub const OPERATORS: &[&str] = &[
    "equals",
    "notEquals",
    "gt",
    "gte",
    "lt",
    "lte",
    "contains",
    "notContains",
    "startsWith",
    "endsWith",
    "in",
    "isEmpty",
    "isNotEmpty",
    "exists",
    "isTrue",
    "isFalse",
];

/// Deepest nesting of condition groups.
const MAX_GROUP_DEPTH: usize = 4;
/// Most conditions in one group, and most switch cases.
const MAX_CONDITIONS: usize = 32;

fn number(v: &Value) -> Option<f64> {
    v.as_f64()
}

fn empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

fn has(haystack: &Value, needle: &Value) -> bool {
    match haystack {
        Value::String(s) => needle.as_str().is_some_and(|n| s.contains(n)),
        Value::Array(a) => a.iter().any(|v| same(v, needle)),
        Value::Object(o) => needle.as_str().is_some_and(|k| o.contains_key(k)),
        _ => false,
    }
}

fn order(op: &str, left: &Value, right: &Value) -> Result<bool> {
    let ordering = match (left, right) {
        (Value::String(a), Value::String(b)) => a.cmp(b),
        _ => {
            let (Some(a), Some(b)) = (number(left), number(right)) else {
                return Err(permanent(format!(
                    "Operator {op} compares two numbers or two strings"
                )));
            };
            a.partial_cmp(&b)
                .ok_or_else(|| permanent("Cannot compare these numbers"))?
        }
    };
    Ok(match op {
        "gt" => ordering.is_gt(),
        "gte" => ordering.is_ge(),
        "lt" => ordering.is_lt(),
        _ => ordering.is_le(),
    })
}

/// Evaluate a condition or a group of conditions (parameters already resolved).
///
/// - condition: `{"left": …, "operator": "gt", "right": …}`
/// - expression condition: `{"expression": <value>}`, true when truthy
/// - group: `{"combinator": "and" | "or", "conditions": [ … ]}`
pub fn evaluate(condition: &Value, depth: usize) -> Result<bool> {
    if depth > MAX_GROUP_DEPTH {
        return Err(permanent(format!(
            "Condition groups nest at most {MAX_GROUP_DEPTH} levels"
        )));
    }
    if let Some(list) = condition.get("conditions") {
        let list = list
            .as_array()
            .ok_or_else(|| permanent("A condition group needs a conditions list"))?;
        if list.is_empty() || list.len() > MAX_CONDITIONS {
            return Err(permanent(format!(
                "A condition group needs 1 to {MAX_CONDITIONS} conditions"
            )));
        }
        let any = match condition["combinator"].as_str().unwrap_or("and") {
            "and" => false,
            "or" => true,
            other => return Err(permanent(format!("Unknown combinator {other}"))),
        };
        for c in list {
            if evaluate(c, depth + 1)? == any {
                return Ok(any);
            }
        }
        return Ok(!any);
    }
    if let Some(v) = condition.get("expression") {
        return Ok(match v {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Number(n) => n.as_f64() != Some(0.0),
            other => !empty(other),
        });
    }
    let left = &condition["left"];
    let right = &condition["right"];
    let op = condition["operator"].as_str().unwrap_or("equals");
    Ok(match op {
        "equals" => same(left, right),
        "notEquals" => !same(left, right),
        "gt" | "gte" | "lt" | "lte" => order(op, left, right)?,
        "contains" => has(left, right),
        "notContains" => !has(left, right),
        "startsWith" | "endsWith" => {
            let (Some(a), Some(b)) = (left.as_str(), right.as_str()) else {
                return Err(permanent(format!("Operator {op} compares strings")));
            };
            if op == "startsWith" {
                a.starts_with(b)
            } else {
                a.ends_with(b)
            }
        }
        "in" => has(right, left),
        "isEmpty" => empty(left),
        "isNotEmpty" => !empty(left),
        "exists" => !left.is_null(),
        "isTrue" => left == &Value::Bool(true),
        "isFalse" => left == &Value::Bool(false),
        other => return Err(permanent(format!("Unknown operator {other}"))),
    })
}

/// Static check of a saved condition tree: known operators and combinators,
/// bounded nesting. Values are not resolved here (they may be expressions).
fn check_condition(condition: &Value, depth: usize) -> Result<()> {
    if depth > MAX_GROUP_DEPTH {
        bail!("Condition groups nest at most {MAX_GROUP_DEPTH} levels")
    }
    if let Some(list) = condition.get("conditions") {
        let list = list
            .as_array()
            .context("A condition group needs a conditions list")?;
        if list.is_empty() || list.len() > MAX_CONDITIONS {
            bail!("A condition group needs 1 to {MAX_CONDITIONS} conditions")
        }
        if !matches!(
            condition.get("combinator").and_then(Value::as_str),
            None | Some("and" | "or")
        ) {
            bail!("A condition group combines with and or or")
        }
        return list.iter().try_for_each(|c| check_condition(c, depth + 1));
    }
    if condition.get("expression").is_some() {
        return Ok(());
    }
    match condition.get("operator") {
        None => Ok(()),
        Some(Value::String(op)) if OPERATORS.contains(&op.as_str()) => Ok(()),
        Some(op) => bail!("Unknown operator {op}"),
    }
}

/// Validate the conditions of a logic.if@2 or logic.switch@1 node at save time.
pub(crate) fn check(node: &Node) -> Result<()> {
    match node.kind.as_str() {
        "logic.if@2" => check_condition(&node.parameters, 0),
        k if registry::base_kind(k) == "logic.switch" => {
            for case in node.parameters["cases"].as_array().into_iter().flatten() {
                if let Some(c) = case.get("condition") {
                    check_condition(c, 1)?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn condition(ctx: NodeContext<'_>) -> NodeFuture<'_> {
    Box::pin(async move {
        let p = registry::params(&ctx)?;
        let result = evaluate(&p, 0)?;
        let port = if result { "true" } else { "false" };
        Ok(json!({"condition": result, "port": port, "value": ctx.data}))
    })
}

fn switch(ctx: NodeContext<'_>) -> NodeFuture<'_> {
    Box::pin(async move {
        let p = registry::params(&ctx)?;
        let value = p.get("value").cloned().unwrap_or_else(|| ctx.data.clone());
        let fallback = p["fallback"].as_str().unwrap_or("default");
        for case in p["cases"].as_array().into_iter().flatten() {
            let port = case["port"]
                .as_str()
                .ok_or_else(|| permanent("Every switch case needs a port"))?;
            let hit = if let Some(c) = case.get("condition") {
                evaluate(c, 0)?
            } else {
                same(&value, &case["equals"])
            };
            if hit {
                return Ok(json!({"port": port, "value": ctx.data, "matched": value}));
            }
        }
        Ok(json!({"port": fallback, "value": ctx.data, "matched": value}))
    })
}

fn merge(ctx: NodeContext<'_>) -> NodeFuture<'_> {
    Box::pin(async move {
        let p = registry::params(&ctx)?;
        let inputs = ctx.inputs;
        Ok(match p["mode"].as_str().unwrap_or("append") {
            // Every live input, keyed by the node it came from.
            "waitAll" => Value::Object(inputs.iter().cloned().collect()),
            // The first live input in connection order.
            "first" => inputs
                .first()
                .map(|(_, v)| v.clone())
                .unwrap_or(Value::Null),
            // One list: arrays are concatenated, other values appended.
            "append" => {
                let mut out = vec![];
                for (_, v) in inputs {
                    match v {
                        Value::Array(a) => out.extend(a.iter().cloned()),
                        other => out.push(other.clone()),
                    }
                    if out.len() > 10_000 {
                        return Err(permanent("Merged list exceeds 10,000 items"));
                    }
                }
                Value::Array(out)
            }
            // Objects with the same value of `key` are merged, in first-seen order.
            "byKey" => {
                let key = p["key"]
                    .as_str()
                    .ok_or_else(|| permanent("Merge by key needs a key"))?;
                let mut order: Vec<String> = vec![];
                let mut merged: BTreeMap<String, serde_json::Map<String, Value>> = BTreeMap::new();
                for (from, v) in inputs {
                    let items = v.as_array().ok_or_else(|| {
                        permanent(format!("Merge by key needs a list of objects from {from}"))
                    })?;
                    for item in items {
                        let object = item.as_object().ok_or_else(|| {
                            permanent(format!("Merge by key needs objects from {from}"))
                        })?;
                        let id = match object.get(key) {
                            Some(Value::String(s)) => s.clone(),
                            Some(v @ (Value::Number(_) | Value::Bool(_))) => v.to_string(),
                            _ => {
                                return Err(permanent(format!(
                                    "An item from {from} has no '{key}' value"
                                )))
                            }
                        };
                        if !merged.contains_key(&id) {
                            order.push(id.clone());
                            if order.len() > 10_000 {
                                return Err(permanent("Merged list exceeds 10,000 items"));
                            }
                        }
                        merged
                            .entry(id)
                            .or_default()
                            .extend(object.iter().map(|(k, v)| (k.clone(), v.clone())));
                    }
                }
                Value::Array(
                    order
                        .into_iter()
                        .map(|id| Value::Object(merged.remove(&id).unwrap_or_default()))
                        .collect(),
                )
            }
            other => return Err(permanent(format!("Unknown merge mode {other}"))),
        })
    })
}

fn engine_owned(ctx: NodeContext<'_>) -> NodeFuture<'_> {
    Box::pin(async move {
        Err(permanent(format!(
            "{} is executed by the engine, not as a handler",
            ctx.node.kind
        )))
    })
}

static IF: FnHandler = FnHandler(condition);
static SWITCH: FnHandler = FnHandler(switch);
static MERGE: FnHandler = FnHandler(merge);
static ENGINE: FnHandler = FnHandler(engine_owned);

fn condition_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "combinator": {"title": "Match", "enum": ["and", "or"]},
            "conditions": {"title": "Conditions", "type": "array", "maxItems": MAX_CONDITIONS},
            "expression": {"title": "Expression"}
        }
    })
}

fn any() -> Value {
    json!({})
}

const OUT: &[&str] = &["out"];

pub(crate) const NODES: &[NodeDescriptor] = &[
    NodeDescriptor {
        kind: "logic.if",
        version: 2,
        title: "If / else (conditions)",
        category: "Logic",
        description: "Evaluates conditions with operators, grouped with and/or. The input continues on the true or false output; out receives the result.",
        ports: &["true", "false", "out"],
        capabilities: &[],
        pauses_for_approval: false,
        flow: Flow::Routing,
        parameters: condition_schema,
        output: || {
            json!({"type": "object", "properties": {
                "condition": {"type": "boolean"}, "port": {"type": "string"}, "value": {}
            }})
        },
        handler: &IF,
    },
    NodeDescriptor {
        kind: "logic.switch",
        version: 1,
        title: "Switch",
        category: "Logic",
        description: "Sends the input to the first case that matches (by value or condition), or to the fallback output.",
        ports: &["out"],
        capabilities: &[],
        pauses_for_approval: false,
        flow: Flow::Routing,
        parameters: || {
            json!({"type": "object", "required": ["cases"], "properties": {
                "value": {"title": "Value"},
                "cases": {"title": "Cases", "type": "array", "maxItems": MAX_CONDITIONS},
                "fallback": {"title": "Fallback output", "type": "string", "minLength": 1, "maxLength": 40}
            }})
        },
        output: || {
            json!({"type": "object", "properties": {
                "port": {"type": "string"}, "value": {}, "matched": {}
            }})
        },
        handler: &SWITCH,
    },
    NodeDescriptor {
        kind: "flow.merge",
        version: 1,
        title: "Merge",
        category: "Flow",
        description: "Combines its live inputs: append (one list), waitAll (object by source node), first (first live input) or byKey (join lists of objects on a key).",
        ports: OUT,
        capabilities: &[],
        pauses_for_approval: false,
        flow: Flow::Plain,
        parameters: || {
            json!({"type": "object", "properties": {
                "mode": {"title": "Mode", "enum": ["append", "waitAll", "first", "byKey"]},
                "key": {"title": "Key (byKey)", "type": "string", "minLength": 1}
            }})
        },
        output: any,
        handler: &MERGE,
    },
    NodeDescriptor {
        kind: "flow.loop",
        version: 1,
        title: "Loop",
        category: "Flow",
        description: "Runs the nodes connected to its body output once per item (at most 10,000), in order, then sends the list of iteration results to done.",
        ports: &["body", "done"],
        capabilities: &[],
        pauses_for_approval: false,
        flow: Flow::Loop,
        parameters: || {
            json!({"type": "object", "required": ["items"], "properties": {
                "items": {"title": "Items", "type": "array", "maxItems": 10000},
                "maxIterations": {"title": "Iteration limit", "type": "integer", "minimum": 1, "maximum": 10000}
            }})
        },
        output: || json!({"type": "array"}),
        handler: &ENGINE,
    },
    NodeDescriptor {
        kind: "flow.subworkflow",
        version: 1,
        title: "Sub-workflow",
        category: "Flow",
        description: "Runs a saved version of another workflow with this node's input and returns its result. The version is pinned for the run; nesting is limited to 8 levels.",
        ports: OUT,
        capabilities: &[],
        pauses_for_approval: false,
        flow: Flow::Subworkflow,
        parameters: || {
            json!({"type": "object", "required": ["workflow"], "properties": {
                "workflow": {"title": "Workflow id", "type": "string", "minLength": 1, "maxLength": 120},
                "version": {"title": "Version", "type": "integer", "minimum": 1},
                "input": {"title": "Input"}
            }})
        },
        output: any,
        handler: &ENGINE,
    },
    NodeDescriptor {
        kind: "flow.wait",
        version: 1,
        title: "Wait",
        category: "Flow",
        description: "Pauses the run until a time or a named event, persisting its state. Until the background timer service exists, waits are resumed explicitly (n3n runs resume-wait or the desktop).",
        ports: OUT,
        capabilities: &[],
        pauses_for_approval: false,
        flow: Flow::Wait,
        parameters: || {
            json!({"type": "object", "properties": {
                "mode": {"title": "Wait for", "enum": ["time", "event"]},
                "seconds": {"title": "Seconds", "type": "number", "minimum": 0, "maximum": 31536000},
                "until": {"title": "Until (Unix seconds)", "type": "number", "minimum": 0},
                "event": {"title": "Event name", "type": "string", "minLength": 1, "maxLength": 120}
            }})
        },
        output: any,
        handler: &ENGINE,
    },
    NodeDescriptor {
        kind: "data.setVariable",
        version: 1,
        title: "Set variable",
        category: "Data",
        description: "Stores a value under a name for later nodes of this run (vars.<name> in language 2) and outputs it.",
        ports: OUT,
        capabilities: &[],
        pauses_for_approval: false,
        flow: Flow::SetVariable,
        parameters: || {
            json!({"type": "object", "required": ["name"], "properties": {
                "name": {"title": "Name", "type": "string", "minLength": 1, "maxLength": 64},
                "value": {"title": "Value"}
            }})
        },
        output: any,
        handler: &ENGINE,
    },
];
