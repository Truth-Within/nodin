# Expressions

Node parameters may contain expressions in `{{ }}`. Which syntax applies depends on the workflow's expression language. The decision and its reasoning are in [ADR-007](../architecture/ADR-007.md).

| Setting | Meaning |
|---|---|
| `settings.expressionLanguage` | `1` (default when absent) or `2`. New desktop workflows are created with `2`. |
| `settings.strictExpressions` | `true` makes a missing path an error (language 2). |

Each run records the language it started with (`expressionLanguage` in the run record). A run is refused, before any state changes, if it was created with a newer language than the engine supports.

## Language 1 (legacy)

A parameter string that starts with `{{` and ends with `}}` is a dotted path, for example `{{input.items.0.name}}`. Numeric segments index arrays. Anything missing is `null`. Nothing else is evaluated: `Hello {{input.name}}` stays as written. Existing workflows keep this behaviour until you change their setting.

## Language 2

### Placeholders

- `{{ expr }}` as the whole string gives the typed value: a number stays a number.
- Inside longer text, `{{ … }}` is interpolated. Strings are inserted as they are, `null` as nothing, and other values as compact JSON.
- `\{{` writes a literal `{{`. An unterminated `{{` is a syntax error.
- A placeholder that is a plain path (letters, digits, `_`, `$`, `-`, separated by dots) means exactly what it meant in language 1. So `{{nodes.fetch-user.id}}` still reads the `fetch-user` node. To subtract, use spaces (`{{ a - b }}`) or brackets (`{{ nodes["fetch-user"].id - 1 }}`).

Syntax is checked when the workflow is saved. Unknown functions are rejected at save time too.

### What expressions can read

| Name | Value |
|---|---|
| `input` | The node's input |
| `nodes.<id>` | Output of a node that already ran (in a loop body, nodes of the enclosing workflow too) |
| `vars.<name>` | Run variables set by `data.setVariable` |
| `variables` | The workflow's static `variables` |
| `run.id`, `run.workflow` | The current run |
| `item`, `index`, `loop` | Inside a loop body: the current item, its index and `{id, index, count}` |

### Operators

In increasing precedence:

| Operators | Notes |
|---|---|
| `c ? a : b` | Conditional |
| `??` | Left side unless it is `null` or missing |
| `\|\|`, `&&` | Short-circuit; truthiness: `null`, `false`, `0`, `""`, `[]` and `{}` are false |
| `==` `!=` | JSON equality; `1 == 1.0` |
| `<` `<=` `>` `>=` `in` | Numbers or strings; `x in list`, `"key" in object`, `"sub" in string` |
| `+` `-` | Numbers; `+` also concatenates two arrays, and joins text when either side is a string (the other side is written as text) |
| `*` `/` `%` | Numbers; dividing by zero is an error |
| `!` `-` (unary) | |
| `.key` `["key"]` `[index]` `f(args)` | Access and calls |

Literals: numbers, `"strings"` or `'strings'`, `true`, `false`, `null`, `[arrays]` and `{"objects": …}`.

Apart from text joining with `+`, type mismatches are errors, never silent coercions: `"a" - 1`, `1 < "a"` and `{} + {}` all fail. Use `merge()` to combine objects.

### Functions

`abs avg boolean ceil coalesce contains endsWith first flatten floor get has isEmpty join keys last len lower max merge min number parseJson range replace reverse round slice sort split startsWith string sum toJson trim type unique upper values`

All of them are pure. There is no function for the clock, randomness, files, the network, the environment or credentials, and none can be added by a workflow. The same expression on the same input always gives the same value.

### Limits

Each evaluation stops with an error when it exceeds any of these:

| Limit | Value |
|---|---|
| Work steps | 100,000 |
| Time | 250 ms |
| Source per placeholder | 8 KiB |
| Nesting depth | 64 |
| String it builds | 1 MiB |
| Array or object it builds | 100,000 entries |

An expression error is a permanent node error: it is not retried, and it follows the node's `error` output when one is connected.

### Strict mode

With `strictExpressions: true`, reading a path that does not exist is an error instead of `null`. `input.maybe ?? "default"` is still allowed.

## Trying expressions

- CLI: `n3n expr eval 'upper(input.name)' --input '{"name":"ada"}'`. Pass `--strict` or `--language 1|2` as needed. If the `--input` object has only `input`, `nodes`, `vars` or `variables` keys it is used as the whole environment; any other value becomes `input`.
- Desktop: the **Expression preview** in the node inspector evaluates in the Rust engine with the workflow's language.
