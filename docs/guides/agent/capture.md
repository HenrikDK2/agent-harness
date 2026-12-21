# Recover evidence without rerunning

Only the designated runner may capture an authorized Cargo test in a trusted, warm checkout. Cargo executes project code. Preserve the approved flags and working directory. POSIX process groups and file locks are required.

```sh
# Keep this inner command identical to the ledger's verified_cmd.
bin/agent run --format cargo-test --timeout 900 -- cargo test --lib --offline
bin/agent log list
bin/agent log find 'panicked at'
```

The ledger's `verified_cmd` is the inner command (`cargo test --lib --offline`), not the `bin/agent run` wrapper. Copy the ID after `log=`. `bin/agent log read ID` shows metadata; `bin/agent log read ID 20-30 47-49` recovers lines under one cap. If tool delivery is truncated, retrieve the remaining ranges from the saved capture; truncated delivery is not a full read. Add `--budget 2000` or `--json`. `--handoff SESSION` selects a runner's session in this worktree. Outside OpenCode the default is `local`. Treat handoffs as private.

Raw merged bytes live under `$XDG_CACHE_HOME/agent-logs` (default `~/.cache/agent-logs`), keyed by worktree and session hashes. Keep up to 32 completed captures per session, 32 MiB each. Exceeding the limit stops the process. A failed capture has no receipt. Logs may contain secrets. Range output decodes UTF-8 with replacement.

Process failures retain their code; signals use 128 + signal, timeout 124. Missing summaries, ignored tests and zero passes block verification even after exit zero. Check required suites and prerequisites against the brief. If the wrapper cannot represent the authorized command, use approved direct verification. Never retry silently.

## After compaction

Use `bin/agent log resume [ID]` with an existing `bin/branch` ledger. Pass the receipt to check its SHA, clean state, directory and exact command. `log list`, `find` and `read` accept `--kind record` for captured tool results or `--kind profile` for step metrics. Older rows lacking scope are excluded.

For indexed reading, pass `--session auto` on each query. `note --focus TASK --fact FACT --next STEP`, `stats` and `snapshot` share that session. Snapshot clears duplicate suppression; `--repeat` forces a reread.
