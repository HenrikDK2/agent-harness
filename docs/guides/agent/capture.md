# Recover evidence without rerunning

Only the runner captures receipts, in a trusted, warm checkout. Tests and builds execute project code. Preserve flags and working directory. Requires POSIX process groups and file locks.

```sh
# Use the ledger's exact inner command. On PASS, substitute the returned ID.
bin/agent run --format cargo-test --timeout 900 -- cargo test --lib --offline
bin/branch round --sha "$(git rev-parse HEAD)" --receipt ID runner PASS 'cargo test --lib --offline'
bin/agent log list
bin/agent log find 'panicked at'
```

`--format check` covers other Cargo checks, Git diff --check, Node --test (TAP) and Python unittest in [exact forms](../../../bin/retrieval/checks.py). `bin/run cargo` needs its fresh child log.

`log read ID` shows metadata. Combine known excerpts: `log read ID 20-30 47-49` or `log batch ID:20-30 OTHER_ID:47-49`. `--handoff SESSION` selects another session in this worktree (default outside OpenCode: `local`). `log import PATH --kind jsonl` accepts local UTF-8 log, json, jsonl or profile files. Search with `log find WORD ID... --scope jsonl`; imports cannot verify.

Private merged logs: `${XDG_CACHE_HOME:-~/.cache}/agent-logs`, per worktree/session. Keep 32 captures, 32 MiB each. Failed capture yields no receipt. Logs may contain secrets. Ranges decode UTF-8 with replacement.

Failures retain exit codes; signals use 128 + signal, timeout 124. Missing summaries, ignored tests and zero passes block verification. Unsupported checks require approved direct verification. Never retry silently.

## Checks while editing

OpenCode workers write `cargo test -p NAME` plainly; the plugin runs `bin/agent check`. Its first line has exit status, counts and log ID, then failures. `tail` and `head` go away; other filters read everything, and the status still shows. Whole workspaces are for the runner. No receipts.

## After compaction

Run the masked result’s `bin/agent log read ID --kind record`. Lost the ID? Use `log list --kind record`. Records contain host-visible text only. Partial captures, missing call IDs and failed writes leave text unmasked. Check original evidence for host omissions.

For runs, records and profiles, repeat the same query with the printed `next` flags (`--offset`, plus `--column` inside long rows). `--limit` counts rows.

`bin/agent log resume` rechecks ledger evidence, as do status and review. Missing, expired or changed receipts block reuse. Direct attestations lack captured evidence. Open rejects require pinned reviewer ACCEPT with `--clears`. `--kind profile` reads host step metrics.

For indexed reading, pass `--session auto` on each query. `note --focus TASK --fact FACT --next STEP`, `stats` and `snapshot` share that session. Snapshot clears duplicate suppression; `--repeat` forces a reread.
