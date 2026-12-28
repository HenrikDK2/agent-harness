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

Run the harness CLI from the target repository. Use the installed `agent` or the absolute path to the harness’s `bin/agent`. Keep `main` checked out in the primary checkout and use separate checkouts for review candidates and other work.

1. Run `agent harness landing install GATE` from the primary checkout on `main`. Replace `GATE` with the repository-relative path to the tracked executable full gate. The installer stores the hook implementation in the repository’s shared Git directory.
2. After reviewing the integrated diff, only the independent reviewer runs `agent harness landing accept FULL_SHA REVIEW_ID` on `ACCEPT`. Use the full candidate commit ID and the review thread ID.
3. From a clean checkout of that candidate, the warm runner runs `agent harness landing gate FULL_SHA`. The gate runs in a temporary local clone at the exact candidate, with `origin/main` at the reviewed base.
4. After success, the lead runs `agent harness landing land FULL_SHA` from the clean primary checkout. It checks the hook and receipts before merging and refuses to overwrite ignored files. A rejected raw `git merge --ff-only` can leave changes staged. If the candidate or base changes, [refresh the review and gate](../../agents/rules/escalation-and-gating.md#escalation--rejects).

Git blocks forced branch copies and renames into a checked-out `main` before touching the source. Keep branch copies and renames away from `main`. Some of those operations can skip the hook when `main` is unchecked, and a rejected rename can remove the source branch.

Reviewer identity relies on trust between users sharing the local account. Configure remote branch protection separately.
