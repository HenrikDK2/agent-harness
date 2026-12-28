# agent CLI

Global bounded file and search commands (capped at 400 lines / 8,000 bytes):

```sh
agent find -e 'fn render' -e 'fn draw' src -g '*.rs'
agent outline src/lib.rs src/main.rs
agent read src/lib.rs 12-36 80-95
agent read src/lib.rs:12-36 src/main.rs:1-20
agent harness sync [--json|--subagent]
agent harness guard
agent harness doctor
agent harness check-paths [FILE...]
```

Needs a POSIX shell, `awk`, and `rg` (or `grep`). `harness` subcommands need Python 3.10+. Use `--` before dash-prefixed paths.

Batch independent reads, merge touching ranges, and check results for truncation trailers.

See [Lookups](lookups.md) for usage conventions.

## Protect local main

Run the harness CLI from the target repository. Use the installed `agent` or the absolute path to the harness’s `bin/agent`.

1. Run `agent harness landing install GATE` once per clone. Replace `GATE` with the repository-relative path to the executable full gate. This installs a Git `reference-transaction` hook for local `main`.
2. After reviewing the integrated diff, only the independent reviewer runs `agent harness landing accept FULL_SHA REVIEW_ID` on `ACCEPT`. Use the full candidate commit ID and the review thread ID.
3. From a clean checkout of that candidate, the warm runner runs `agent harness landing gate FULL_SHA`.
4. After success, the lead runs `agent harness landing land FULL_SHA` from a clean `main` checkout. It checks the hook and receipts before merging. A rejected raw `git merge --ff-only` can leave changes staged. If the candidate or base changes, [refresh the review and gate](../../agents/rules/escalation-and-gating.md#escalation--rejects).

The hook checks local reference transactions. Git can skip the hook for forced branch copies and renames, and a rejected rename can remove the source branch. Keep branch copies and renames away from `main`. On the files ref backend, packing refs can report a rejected deletion during loose-ref cleanup for `main`.

Reviewer identity relies on trust between users sharing the local account. Configure remote branch protection separately.
