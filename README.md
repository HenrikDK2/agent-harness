# agent-harness

Minimal rules, cache hygiene, and bounded lookup CLI for coding agents.

- **[`AGENTS.md`](AGENTS.md)**: compact self-contained ruleset (≤ 1,000 chars) covering tool enforcement, tiered model selection (no hardcoded model names), cache hygiene, docs/API standards, performance benchmarking, and engineering discipline.
- **[`bin/agent`](bin/agent)**: bounded `files`, `read`, `find`, and `outline` (400 lines / 8,000 bytes), plus `agent harness guard` (`PreToolUse` Bash hook blocking raw `cat`/`head`/`tail`/`sed -n`/`grep`/`rg`/`git grep`/Python file readers), `agent harness check` (flags stray scratch files, `time.sleep` in tests, and newly invented env vars), and `agent harness doctor`.
- **[`cloud-setup.sh`](cloud-setup.sh)**: installs `agent` on `PATH`, enables `agent harness guard` + compaction window in Claude Code, and inlines `AGENTS.md` into `~/.claude/CLAUDE.md`, `~/.gemini/GEMINI.md`, and `$CODEX_HOME/AGENTS.md` for turn-0 loading.
- **[`.codex/config.toml`](.codex/config.toml)**: Codex compaction/cache window settings.
- **[`skills/grill-me/SKILL.md`](skills/grill-me/SKILL.md)**: `/grill-me` skill for talking through ideas and design decisions one sharp question at a time.
- **[`workflows/`](workflows/)**: opt-in workflows (not loaded by default); list them with `agent workflows`.

## Quick usage

```sh
agent files src -g '*.rs'
agent find -e 'fn render' -e 'fn draw' src -g '*.rs'
agent outline src/lib.rs src/main.rs
agent read src/lib.rs 12-36 80-95
agent read src/lib.rs:12-36 src/main.rs:1-20
agent workflows
agent harness guard
agent harness check
agent harness doctor
```

## Reusable evaluation suite (2 + 2 agents)

```sh
./tests/check-harness
python3 tests/eval_suite.py setup  --out /tmp/harness-eval
python3 tests/eval_suite.py verify --out /tmp/harness-eval
python3 tests/eval_suite.py clean  --out /tmp/harness-eval
```

## License

[PolyForm Noncommercial License 1.0.0](LICENSE) — Copyright (c) 2026 HenrikDK2
