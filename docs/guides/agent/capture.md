# Recover evidence without rerunning

Only runners capture receipts, in trusted warm checkouts: checks execute project code. Preserve flags and working directory. Needs POSIX process groups and file locks.

```sh
# The ledger's exact inner command. On PASS, use its ID.
bin/agent run --format cargo-test --timeout 900 -- cargo test --lib --offline
bin/branch round --sha "$(git rev-parse HEAD)" --receipt ID runner PASS 'cargo test --lib --offline'
bin/agent log list
bin/agent log find 'panicked at'
```

`--format check` covers other Cargo checks, Git diff --check, Node --test (TAP) and Python unittest in [exact forms](../../../bin/retrieval/checks.py), and [committed ones](../../agents/rules/checks.md#project-bindings). `bin/run cargo` needs its fresh child log.

`log read ID` shows metadata; excerpts: `log read ID 20-30 47-49` or `log batch ID:20-30 OTHER_ID:47-49`, and check every range. `--handoff SESSION` selects another session in this worktree (default outside OpenCode: `local`). `log import PATH --kind jsonl` takes UTF-8 log, json, jsonl or profile files. Search: `log find WORD ID... --scope jsonl`. Imports cannot verify.

Private logs: `${XDG_CACHE_HOME:-~/.cache}/agent-logs`, per worktree and session; 32 captures of 32 MiB. Overflow stops execution; failed capture yields no receipt. Logs may contain secrets.

Failures keep exit codes; signals 128 + signal, timeout 124. Missing summaries, ignored tests or zero passes block verification. Check required suites and prerequisites. Unsupported checks require approved direct verification. Never retry silently. [Unchanged checks aren't rerun](../../agents/rules/checks.md#the-command-wrapper).

## Checks while editing

OpenCode workers write `cargo test -p NAME` plainly, without `tail` or `head`; the plugin shows exit status, counts, log ID and failures. No receipt.

## Landing

`bin/branch --branch NAME land` (lead only) needs an accepted, clean HEAD and its dependencies. It merges `--base` (`main`), fast-forwards it and removes worktree and branch, or names what blocks it. Never pushes.

## After compaction

Run the masked result’s `log read ID --kind record` (lost ID: `log list --kind record`). Records hold host-visible text only. Partial captures, missing call IDs and failed writes stay unmasked. Check original evidence for host omissions.

For more rows, repeat the query with the printed `next` flags. Keep the log set fixed while paging.

`bin/agent log resume`, status and review recheck ledger evidence; missing, expired or changed receipts block reuse. Direct attestations lack captured evidence. Open rejects require pinned reviewer ACCEPT with `--clears`. `--kind profile` reads host step metrics.

For indexed reading, pass `--session auto` on each query. `note --focus TASK --fact FACT --next STEP`, `stats` and `snapshot` share that session. Snapshot clears duplicate suppression; `--repeat` rereads.
