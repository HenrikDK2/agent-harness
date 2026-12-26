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
