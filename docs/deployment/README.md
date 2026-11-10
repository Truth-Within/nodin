> Historical Python/Electron prototype documentation. These commands and capabilities do not describe the Rust migration. See [Rust status](../development/RUST-STATUS.md) and the root README for the active product.

# Background operation
The engine is a separate process and persists when the desktop closes. `n3n up --detach` starts it; `n3n engine stop` shuts it down gracefully. State lives in NODIN_HOME or ~/.nodin. Two independent NODIN_HOME directories produce separate installations; a per-directory OS lock prevents duplicate engines.

Schedules use fixed intervals, not cron. Missed occurrences are skipped after downtime. Running executions become interrupted after a crash; queued executions are picked up again. There is no automatically installed login/startup service.

For opt-in Linux login integration, a user may create a systemd user unit whose ExecStart is the absolute packaged n3n path followed by `engine serve`, and Restart=on-failure. This configuration has not been installed or systemd-tested in this session. Windows startup/service integration is not implemented.

Remote workers, Redis/PostgreSQL coordinator storage, secure worker enrollment and distributed routing are planned, not operational.
