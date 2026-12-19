//! The expression language (ADR-007): language 1 compatibility, language 2
//! semantics, the function library and the security limits.
use nodin_core::expr::{self, Options};
use serde_json::{json, Value};
use std::time::Duration;

fn env() -> Value {
    json!({
        "input": {"name": "Ada", "age": 36, "tags": ["a", "b", "c"], "price": 2.5, "qty": 4, "empty": ""},
        "nodes": {"fetch-user": {"id": 7, "items": [{"k": 1}, {"k": 2}]}, "a": 3},
        "vars": {"count": 2},
        "variables": {"region": "eu"}
    })
}

fn v2() -> Options {
    Options::language(2, false)
}

fn eval(src: &str) -> Value {
    expr::evaluate(src, &env(), &v2()).unwrap_or_else(|e| panic!("{src}: {e}"))
}

fn eval_err(src: &str) -> String {
    expr::evaluate(src, &env(), &v2())
        .expect_err(src)
        .to_string()
}

fn resolve(v: Value) -> Value {
    expr::resolve(&v, &env(), &v2()).unwrap()
}

#[test]
fn language_one_is_the_exact_legacy_resolver() {
    let o = Options::default();
    let r = |v: Value| expr::resolve(&v, &env(), &o).unwrap();
    assert_eq!(r(json!("{{input.name}}")), "Ada");
    assert_eq!(r(json!("{{nodes.fetch-user.items.1.k}}")), 2);
    assert_eq!(r(json!("{{input.missing.deep}}")), Value::Null);
    // Interpolation and operators are not evaluated in language 1.
    assert_eq!(r(json!("Hello {{input.name}}")), "Hello {{input.name}}");
    assert_eq!(r(json!("{{ input.age + 1 }}")), Value::Null);
    assert_eq!(r(json!({"a": ["{{input.age}}"]})), json!({"a": [36]}));
}

#[test]
fn language_two_keeps_plain_paths_with_dashes() {
    assert_eq!(resolve(json!("{{nodes.fetch-user.id}}")), 7);
    assert_eq!(resolve(json!("{{ nodes.fetch-user.items.0.k }}")), 1);
    assert_eq!(resolve(json!("{{nodes[\"fetch-user\"].id}}")), 7);
    assert_eq!(resolve(json!("{{ nodes.a - 1 }}")), 2);
}

#[test]
fn interpolation_and_escapes() {
    assert_eq!(
        resolve(json!("Hi {{input.name}}, {{input.age}}")),
        "Hi Ada, 36"
    );
    assert_eq!(
        resolve(json!("tags={{input.tags}}")),
        "tags=[\"a\",\"b\",\"c\"]"
    );
    assert_eq!(resolve(json!("[{{input.nothing}}]")), "[]");
    assert_eq!(
        resolve(json!("literal \\{{input.name}}")),
        "literal {{input.name}}"
    );
    assert_eq!(
        resolve(json!("{{ input.age }}")),
        36,
        "whole placeholder keeps its type"
    );
}

#[test]
fn operators() {
    assert_eq!(eval("input.price * input.qty"), 10.0);
    assert_eq!(eval("7 % 3 + 2 * 3 - 1"), 6);
    assert_eq!(eval("10 / 4"), 2.5);
    assert_eq!(eval("\"a\" + \"b\""), "ab");
    assert_eq!(eval("[1] + [2]"), json!([1, 2]));
    assert_eq!(eval("input.age >= 18 && input.name == \"Ada\""), true);
    assert_eq!(eval("!(1 < 2) || false"), false);
    assert_eq!(eval("\"b\" in input.tags"), true);
    assert_eq!(eval("\"name\" in input"), true);
    assert_eq!(eval("input.missing ?? \"default\""), "default");
    assert_eq!(eval("input.age > 40 ? \"old\" : \"young\""), "young");
    assert_eq!(
        eval("{\"x\": [1, 2][1], \"y\": -input.qty}"),
        json!({"x": 2, "y": -4})
    );
    assert_eq!(eval("vars.count + 1"), 3);
    assert_eq!(eval("1 == 1.0"), true);
    assert_eq!(eval("\"abc\" < \"abd\""), true);
    // Short-circuit: the right side is not evaluated.
    assert_eq!(eval("false && len(1)"), false);
    assert_eq!(eval("true || len(1)"), true);
}

#[test]
fn type_errors_are_reported_not_coerced() {
    assert!(eval_err("1 / 0").contains("zero"));
    assert!(eval_err("\"a\" - 1").contains("-"));
    assert!(eval_err("1 < \"a\"").contains("compare"));
    assert!(eval_err("nosuch(1)").contains("unknown function"));
    assert!(expr::evaluate("1 +", &env(), &v2()).is_err());
    assert!(expr::evaluate("(1", &env(), &v2()).is_err());
}

#[test]
fn function_library() {
    let cases = [
        ("len(input.tags)", json!(3)),
        ("upper(input.name)", json!("ADA")),
        ("lower(\"AbC\")", json!("abc")),
        ("trim(\"  x \")", json!("x")),
        ("split(\"a,b\", \",\")", json!(["a", "b"])),
        ("join(input.tags, \"-\")", json!("a-b-c")),
        ("replace(\"aXbX\", \"X\", \"_\")", json!("a_b_")),
        ("contains(input.name, \"d\")", json!(true)),
        ("startsWith(input.name, \"A\")", json!(true)),
        ("endsWith(input.name, \"a\")", json!(true)),
        ("slice(input.tags, 1)", json!(["b", "c"])),
        ("first(input.tags)", json!("a")),
        ("last(input.tags)", json!("c")),
        ("reverse([1, 2])", json!([2, 1])),
        ("sort([3, 1, 2])", json!([1, 2, 3])),
        ("unique([1, 1, 2])", json!([1, 2])),
        ("flatten([[1], [2, [3]]])", json!([1, 2, [3]])),
        ("sum([1, 2, 3])", json!(6)),
        ("avg([2, 4])", json!(3)),
        ("min([3, 1])", json!(1)),
        ("max([3, 1])", json!(3)),
        ("abs(-2)", json!(2)),
        ("round(2.567, 2)", json!(2.57)),
        ("floor(2.7)", json!(2)),
        ("ceil(2.1)", json!(3)),
        ("number(\"42\")", json!(42)),
        ("string(42)", json!("42")),
        ("boolean(\"\")", json!(false)),
        ("type(input.tags)", json!("array")),
        ("keys({\"b\": 1, \"a\": 2})", json!(["a", "b"])),
        ("values({\"a\": 1})", json!([1])),
        ("has(input, \"age\")", json!(true)),
        ("get(input, \"tags.1\")", json!("b")),
        ("merge({\"a\": 1}, {\"b\": 2})", json!({"a": 1, "b": 2})),
        ("coalesce(null, input.missing, 3)", json!(3)),
        ("isEmpty(input.empty)", json!(true)),
        ("range(3)", json!([0, 1, 2])),
        ("toJson({\"a\": 1})", json!("{\"a\":1}")),
        ("parseJson(\"[1,2]\")", json!([1, 2])),
    ];
    for (src, expected) in cases {
        let got = eval(src);
        let equal = match (got.as_f64(), expected.as_f64()) {
            (Some(a), Some(b)) => (a - b).abs() < 1e-9,
            _ => got == expected,
        };
        assert!(equal, "{src}: got {got}, expected {expected}");
    }
    // Every documented function is callable (unknown names fail differently).
    for f in expr::FUNCTIONS {
        let err = expr::evaluate(&format!("{f}()"), &env(), &v2())
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(!err.contains("unknown function"), "{f}: {err}");
    }
}

#[test]
fn strict_mode_turns_missing_paths_into_errors() {
    let strict = Options::language(2, true);
    let err = expr::evaluate("input.missing", &env(), &strict)
        .unwrap_err()
        .to_string();
    assert!(err.contains("missing"), "{err}");
    assert!(expr::resolve(&json!("{{input.nope}}"), &env(), &strict).is_err());
    // ?? still tolerates a missing left side.
    assert_eq!(
        expr::evaluate("input.missing ?? 1", &env(), &strict).unwrap(),
        1
    );
    assert_eq!(
        expr::evaluate("input.name", &env(), &strict).unwrap(),
        "Ada"
    );
}

#[test]
fn no_side_effects_or_ambient_authority() {
    // There is no way to name the clock, randomness, files, the network,
    // credentials or the process: such calls are unknown functions.
    for name in [
        "now",
        "random",
        "readFile",
        "fetch",
        "env",
        "credential",
        "eval",
        "exec",
        "require",
        "import",
    ] {
        assert!(
            eval_err(&format!("{name}()")).contains("unknown function"),
            "{name}"
        );
        // Rejected when the workflow is saved, not only when it runs.
        assert!(expr::check_syntax(&json!(format!("{{{{ {name}() }}}}"))).is_err());
    }
    // Deterministic: the same input gives the same output.
    assert_eq!(eval("sort(keys(input))"), eval("sort(keys(input))"));
}

#[test]
fn limits_stop_runaway_expressions() {
    // Source size.
    let long = format!("{{{{ {} }}}}", "1 + ".repeat(5000) + "1");
    assert!(expr::check_syntax(&json!(long)).is_err());
    // Nesting depth.
    let deep = format!("{}1{}", "(".repeat(200), ")".repeat(200));
    assert!(eval_err(&deep).contains("deep"));
    // Output size: doubling a string past 1 MiB.
    let mut src = "\"xxxxxxxxxxxxxxxx\"".to_string();
    for _ in 0..20 {
        src = format!("({src} + {src})");
    }
    assert!(expr::evaluate(&src, &env(), &v2()).is_err());
    // Collection size.
    assert!(eval_err("range(1000000)").contains("100000"));
    // Step budget.
    let tight = Options {
        max_steps: 50,
        ..v2()
    };
    let err = expr::evaluate("sum(range(1000))", &env(), &tight)
        .unwrap_err()
        .to_string();
    assert!(err.contains("step limit"), "{err}");
    // Wall-clock deadline.
    let instant = Options {
        timeout: Duration::ZERO,
        ..v2()
    };
    assert!(expr::evaluate("sum(range(50000))", &env(), &instant).is_err());
}

#[test]
fn syntax_check_finds_errors_before_a_run() {
    assert!(expr::check_syntax(&json!({"a": "{{ 1 + }}"})).is_err());
    assert!(expr::check_syntax(&json!(["ok {{ input.x }}", "{{ (1 }}"])).is_err());
    assert!(expr::check_syntax(&json!({"a": "{{ input.x ?? 1 }}", "b": "plain"})).is_ok());
    // An unterminated placeholder is an error in language 2; escape it to keep the text.
    assert!(expr::check_syntax(&json!("unterminated {{ input")).is_err());
    assert!(expr::check_syntax(&json!("literal \\{{ input")).is_ok());
}

mod properties {
    use super::*;
    use proptest::prelude::*;

    fn atom() -> impl Strategy<Value = String> {
        prop_oneof![
            any::<i32>().prop_map(|n| n.to_string()),
            "[a-z]{0,6}".prop_map(|s| format!("\"{s}\"")),
            Just("input.age".to_string()),
            Just("input.tags".to_string()),
            Just("nodes.fetch-user.items".to_string()),
            Just("null".to_string()),
            Just("true".to_string()),
            Just("range(5)".to_string()),
        ]
    }

    fn expression() -> impl Strategy<Value = String> {
        atom().prop_recursive(6, 64, 4, |inner| {
            let ops = prop::sample::select(vec![
                "+", "-", "*", "/", "%", "==", "!=", "<", "<=", ">", ">=", "&&", "||", "??", "in",
            ]);
            let funcs = prop::sample::select(expr::FUNCTIONS.to_vec());
            prop_oneof![
                (inner.clone(), ops, inner.clone()).prop_map(|(a, o, b)| format!("({a} {o} {b})")),
                (funcs, prop::collection::vec(inner.clone(), 0..3))
                    .prop_map(|(f, args)| format!("{f}({})", args.join(", "))),
                (inner.clone(), inner.clone(), inner.clone())
                    .prop_map(|(c, a, b)| format!("({c} ? {a} : {b})")),
                inner.clone().prop_map(|a| format!("!{a}")),
                (inner.clone(), any::<u8>()).prop_map(|(a, i)| format!("{a}[{}]", i % 4)),
                prop::collection::vec(inner, 0..4).prop_map(|v| format!("[{}]", v.join(", "))),
            ]
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 10_000, .. ProptestConfig::default() })]

        /// Any generated expression evaluates or errors: no panic, and every
        /// value it builds stays inside the size limits.
        #[test]
        fn generated_expressions_never_panic_or_escape_limits(src in expression()) {
            if let Ok(v) = expr::evaluate(&src, &env(), &v2()) {
                prop_assert!(v.to_string().len() <= 8 * expr::MAX_STRING, "{src}");
            }
        }

        /// Arbitrary text inside a template never panics the parser.
        #[test]
        fn arbitrary_templates_never_panic(text in "\\PC{0,64}") {
            let _ = expr::check_syntax(&json!(format!("{{{{{text}}}}}")));
            let _ = expr::resolve(&json!(format!("a {{{{{text}}}}} b")), &env(), &v2());
            let _ = expr::resolve(&json!(text.clone()), &env(), &Options::default());
        }

        /// Plain paths mean the same in both languages (compatibility).
        #[test]
        fn plain_paths_agree_across_languages(path in prop::sample::select(vec![
            "input.name", "input.tags.2", "nodes.fetch-user.items.1.k", "input.nope.x", "variables.region", "nodes.a",
        ])) {
            let template = json!(format!("{{{{{path}}}}}"));
            let one = expr::resolve(&template, &env(), &Options::default()).unwrap();
            let two = expr::resolve(&template, &env(), &v2()).unwrap();
            prop_assert_eq!(one, two);
        }
    }
}
