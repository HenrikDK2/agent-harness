# agent-harness

Reusable multi-agent coding harness: three-band routing, diff-only review, warm-build runner checks, checklists, OpenCode compaction/routing plugin, and branch ledger CLI.

## Quickstart

```sh
# Install in any repo (submodule + AGENTS.md + CLAUDE.md + bin/branch + bin/peek)
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh

# With OpenCode config
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh -s -- --opencode

# Update anytime
.agent-harness/install.sh --update

# Global install
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh -s -- --global
```

Customize placeholders in `AGENTS.md` (`<project>`, `<verify-cmd>`, `<project-gate>`, `<base-branch>`, `<architecture-doc>`, `<quality-gates>`, `<docs-index>`, `<protected-paths>`).

`install.sh` wires a `SessionStart` auto-sync hook (`.agents/hooks.json`, `.claude/settings.json`, OpenCode plugin) so fresh lead sessions auto-update; set `AGENT_HARNESS_NO_SYNC=1` to disable.

## Extending per project
Never edit `.agent-harness/` in consumer repos (breaks auto-sync). Put project deltas in:
- Root `AGENTS.md` (`## Project extensions`) for short inline rules.
- Optional overlays (loaded *after* base): `docs/agents/rules/project.md`, `docs/agents/roles/<role>.md`, `docs/agents/checklists/<name>.md`.
- OpenCode: opt in `{file:../docs/agents/...}` in `.opencode/opencode.jsonc`.

**Overlays extend, never replace** base rules; project rules win only on explicit contradictions.

## Layout
| Path | Purpose |
| --- | --- |
| `install.sh` | Idempotent installer/updater |
| `AGENTS.md.template` | Starter root instructions |
| `bin/branch` | Per-branch JSON ledger, contracts, rounds, metrics |
| `bin/peek` | Bounded file read, search, outline CLI |
| `bin/check-harness` | Zero-token docs, links, parity, syntax, test audit |
| `bin/harness-doctor` | Check checkout, `.opencode/compact` sync, `bin/branch` shim |
| `bin/sync-harness` | Fail-open `SessionStart` updater |
| `.opencode/` | Agents, permissions, Band router, shell guard, compaction |
| [`docs/README.md`](docs/README.md) | Top-level docs index (`<docs-index>`) |
| `docs/agents/` | Rules, roles, providers, checklists, workflows |

## Workflow & routing
Group cohesive batches, minimize writers, sequence, assign band last ([planning](docs/agents/rules/planning.md)):
- **Band 1** (`runner`, `scout`, Band 1 `reviewer`): warm-workspace checks, compiled tests, benchmarks, mechanical/docs batches, rebases/merges, lookups, docs reviews.
- **Band 2** (`worker`, `reviewer`, Band 2 `scout`): **default** for clear, cohesive code/reviews (`<10 s` checks, ~5–8 item checkpoints, delta reviews, disconfirming research).
- **Band 3** (`lead`, `worker-big`, Band 3 `reviewer`): coordination + **content-gated** ambiguity, sprawling/coupled scope, security, concurrency, SOTA audits (`#xhigh`), takeovers, `ESCALATE BAND`.

Workers skip heavy builds; `reviewer`s audit immutable `<accepted>..<sha>` diffs in parallel; one warm `runner` batches `<project-gate>`, tests, and benchmarks before landing exact accepted SHAs.

See [docs/README.md](docs/README.md), [docs/agents/README.md](docs/agents/README.md), and [token-quality.md](docs/agents/rules/token-quality.md).

## License

[MIT](LICENSE)
