# Recover evidence without rerunning

Only the runner may capture authorized checks in a trusted, warm checkout. Tests and builds execute project code. Preserve flags and working directory. Requires POSIX process groups and file locks.

```sh
# Use the ledger's exact inner command. On PASS, substitute the returned ID.
bin/agent run --format cargo-test --timeout 900 -- cargo test --lib --offline
bin/branch round --sha "$(git rev-parse HEAD)" --receipt ID runner PASS 'cargo test --lib --offline'
bin/agent log list
bin/agent log find 'panicked at'
```

`--format check` covers Cargo build/check/clippy, nextest run, metadata --no-deps, fmt --check, Git diff --check, Node --test (TAP) and Python unittest. For `bin/run cargo` use the same format except fmt; capture needs its fresh child log. See [exact forms](../../../bin/retrieval/checks.py).

`log read ID` shows metadata. Combine known excerpts: `log read ID 20-30 47-49` or `log batch ID:20-30 OTHER_ID:47-49`. Check all ranges within the shared budget. `--handoff SESSION` selects another session in this worktree (default outside OpenCode: `local`). `log import PATH --kind jsonl` accepts local UTF-8 log, json, jsonl or profile files. Search with `log find WORD ID... --scope jsonl`; imports cannot verify.

Private merged logs: `$XDG_CACHE_HOME/agent-logs` (default `~/.cache/agent-logs`), per worktree/session. Keep 32 captures, 32 MiB each. Overflow stops execution; failed capture yields no receipt. Logs may contain secrets. Ranges decode UTF-8 with replacement.

Failures retain exit codes; signals use 128 + signal, timeout 124. Missing summaries, ignored tests and zero passes block verification. Check required suites and prerequisites. Unsupported checks require approved direct verification. Never retry silently.

## After compaction

Run the masked result’s `bin/agent log read ID --kind record`. Lost the ID? Use `log find WORD --kind record` or `log list --kind record`. Records contain host-visible text only. Partial captures, missing call IDs and failed writes leave text unmasked. Check original evidence for host omissions.

For runs, records and profiles, repeat the same query with the printed `next` flags (`--offset`, plus `--column` inside long rows). `--limit` counts rows. Keep the log set fixed while paging.

`bin/agent log resume` automatically rechecks ledger evidence, as do status and review. Missing, expired or changed receipts block reuse. Direct attestations lack captured evidence. Open rejects require pinned reviewer ACCEPT with `--clears`. `--kind profile` reads host step metrics.

For indexed reading, pass `--session auto` on each query. `note --focus TASK --fact FACT --next STEP`, `stats` and `snapshot` share that session. Snapshot clears duplicate suppression; `--repeat` forces a reread.
