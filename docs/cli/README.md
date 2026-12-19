> Historical Python/Electron prototype documentation. These commands and capabilities do not describe the Rust migration. See [Rust status](../development/RUST-STATUS.md) and the root README for the active product.

# n3n command reference
All command output is JSON; errors use stderr and a nonzero exit code. Use `n3n --help` or any subcommand's `--help`. Global `--json` is optional and precedes the subcommand.

- `n3n up --detach`: start or reuse the independent local engine.
- `n3n dev`: open the development desktop; requires source dependencies.
- `n3n doctor`: inspect engine and optional tool availability.
- `n3n engine start|stop`: manage the engine.
- `n3n workflow list`
- `n3n workflow import FILE`
- `n3n workflow export ID`: print the portable definition to stdout.
- `n3n workflow validate FILE`: exit 2 for invalid definitions.
- `n3n workflow run ID --input '{"value":1}' --wait`: exit 3 for a non-success terminal/pause state.
- `n3n workflow schedule ID --every 60` / `n3n workflow unschedule ID`
- `n3n workflow versions ID`
- `n3n workflow grant ID FILE`: explicitly approve capability JSON.
- `n3n workflow import-n8n FILE`: produce a conversion report without silently saving.
- `n3n runs list|get ID|cancel ID|resume ID|approve ID`
- `n3n runs resume-wait RUN WAIT_ID [--payload JSON] [--early]`: continue a run paused on `flow.wait`; timer waits need `--early` before they are due
- `n3n runs resume-token [--payload JSON]`: resume an event wait by the token printed when it started, read from standard input
- `n3n expr eval EXPRESSION [--input JSON] [--strict] [--language 1|2]`: evaluate an expression offline with the engine's limits (docs/workflow-engine/expressions.md)
- `n3n plugins list|install FILE|remove ID`
- `n3n integrations list`
- `n3n credentials list|set ID`: secret entry uses a hidden interactive prompt.
- `n3n logs --follow`
- `n3n backup PATH`: consistent SQLite backup; separately preserve the vault key securely.

There are no commands for remote workers or autonomous agents. Do not assume n8n command compatibility.
