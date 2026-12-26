# Recover evidence without rerunning

Only runners capture receipts, in trusted warm checkouts: checks execute project code. Preserve flags and working directory. Needs POSIX process groups and file locks.

```sh
# The ledger's exact inner command. On PASS, use its ID.
bin/agent run --format cargo-test --timeout 900 -- cargo test --lib --offline
bin/agent branch round --sha "$(git rev-parse HEAD)" --receipt ID runner PASS 'cargo test --lib --offline'
bin/agent log list
bin/agent log find 'panicked at'
```

`--format check` captures supported Cargo checks, `git diff --check`, `node --test` (TAP and spec), `python3 -m unittest`, `pytest` and `python3 -m pytest`. The [adapter](../../../lib/checks.py) and [committed bindings](../../agents/rules/checks.md#project-bindings) define accepted commands. `bin/run cargo` needs its fresh child log.

`log read ID` shows metadata. Read ranges with `log read ID 20-30 47-49` or `log batch ID:20-30 OTHER_ID:47-49`. `--handoff SESSION` selects another session in this worktree. `log import PATH` infers log, JSON or JSONL from the extension. Override with `--kind`. Search with `log find WORD ID... --scope jsonl`. Imports cannot verify.

Private logs: `${XDG_CACHE_HOME:-~/.cache}/agent-logs`, per worktree and session; 32 captures, 32 MiB each. Overflow stops execution; failed capture yields no receipt. Logs may hold secrets.

Failures keep exit codes. Signals return 128 + signal, timeouts 124. Missing summaries, ignored tests or zero passes block verification. Unsupported checks require approved direct verification. [Unchanged checks aren't rerun](../../agents/rules/checks.md#the-command-wrapper).

## Checks while editing

OpenCode workers write `cargo test -p NAME` plainly, without `tail` or `head`; the plugin shows exit status, counts, log ID and failures. No receipt.

## Landing

`bin/agent branch --branch NAME land` (lead only) needs an accepted, clean HEAD and its dependencies. Merges `--base` (`main`), fast-forwards, removes worktree and branch, or names what blocks it. Never pushes.

## After compaction

Run a reduced result’s `log read ID --kind record` (lost ID: `log list --kind record`). Records hold only host-visible text. Partial captures, missing call IDs and failed writes stay verbatim. Check originals for host omissions.

For more rows, repeat queries with the printed `next` flags. Keep the log set fixed while paging.

`bin/agent log resume`, status and review recheck ledger evidence; missing, expired or changed receipts block reuse. Direct attestations lack captured evidence. Open rejects require pinned reviewer ACCEPT with `--clears`. `--kind profile` reads host step metrics.

For indexed reading, pass `--session auto` on each query. `note --focus TASK --fact FACT --next STEP`, `stats` and `snapshot` share that session. Snapshot clears duplicate suppression; `--repeat` rereads.
