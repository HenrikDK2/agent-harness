# Recover evidence without rerunning

Only the runner may capture authorized Cargo tests in a trusted, warm checkout. Cargo executes project code. Preserve flags and working directory. Requires POSIX process groups and file locks.

```sh
# Keep this inner command identical to the ledger's verified_cmd.
bin/agent run --format cargo-test --timeout 900 -- cargo test --lib --offline
bin/agent log list
bin/agent log find 'panicked at'
```

Record `cargo test --lib --offline` as `verified_cmd`. Copy `log=ID`. `bin/agent log read ID` shows metadata; `bin/agent log read ID 20-30 47-49` recovers lines. Retrieve any missing ranges before claiming a full read. Add `--budget 2000` or `--json`. `--handoff SESSION` selects another session in this worktree (default outside OpenCode: `local`).

Private merged logs: `$XDG_CACHE_HOME/agent-logs` (default `~/.cache/agent-logs`), per worktree/session. Keep 32 captures, 32 MiB each. Overflow stops execution; failed capture yields no receipt. Logs may contain secrets. Ranges decode UTF-8 with replacement.

Failures retain exit codes; signals use 128 + signal, timeout 124. Missing summaries, ignored tests and zero passes block verification. Check required suites and prerequisites. Unsupported checks require approved direct verification. Never retry silently.

## After compaction

Run the masked result’s `bin/agent log read ID --kind record`. Lost the ID? Use `log find WORD --kind record` or `log list --kind record`. Records contain host-visible text only. Partial captures, missing call IDs and failed writes leave text unmasked. Check original evidence for host omissions.

For runs, records and profiles, repeat the same query with the printed `next` flags (`--offset`, plus `--column` inside long rows). `--limit` counts rows. Keep the log set fixed while paging.

Use `bin/agent log resume [ID]` with an existing `bin/branch` ledger. Pass the receipt to check its SHA, clean state, directory and exact command. `log list`, `find` and `read` accept `--kind record` for captured tool results or `--kind profile` for step metrics. Older rows lacking scope are excluded.

For indexed reading, pass `--session auto` on each query. `note --focus TASK --fact FACT --next STEP`, `stats` and `snapshot` share that session. Snapshot clears duplicate suppression; `--repeat` forces a reread.
