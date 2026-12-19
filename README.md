# agent-harness

Reusable multi-agent coding harness with three-band routing, role prompts, checklists, an OpenCode compaction plugin, and a branch ledger CLI.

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

Customize placeholders in `AGENTS.md` (`<project>`, `<verify-cmd>`, `<base-branch>`, `<architecture-doc>`, `<docs-index>`, `<protected-paths>`).

`install.sh` wires a `SessionStart` auto-sync hook (`.agents/hooks.json`, `.claude/settings.json`, OpenCode plugin) so fresh lead sessions pull updates automatically; set `AGENT_HARNESS_NO_SYNC=1` to disable.

## Layout

| Path | Purpose |
| --- | --- |
| `install.sh` | Idempotent installer and updater |
| `AGENTS.md.template` | Starter root instructions |
| `bin/branch` | Per-branch JSON ledger and metrics CLI |
| `bin/peek` | Bounded file read, search, and outline CLI |
| `bin/check-harness` | Zero-token audit for docs, links, parity, shell syntax, and tests |
| `bin/sync-harness` | Fail-open `SessionStart` harness updater |
| `.opencode/` | OpenCode agents, permissions, and compaction plugin |
| `docs/agents/` | Rules, roles, provider mappings, and checklists |

## Three-band routing

- **Band 1** (`runner`, `scout`, Band 1 `reviewer`): mechanical/config/docs batches, rebases, reruns, lookups, docs-only reviews.
- **Band 2** (`worker`, Band 2 `scout`/`reviewer`): small features, bug fixes, performance work, scoped validation, research, small reviews.
- **Band 3** (`lead`, `worker-big`, Band 3 `reviewer`): larger tasks, security boundaries, concurrency/timing fixes, security reviews, escalated takeovers.

Work is inventoried, grouped, sequenced, and assigned to a model band last ([docs/agents/rules/planning.md](docs/agents/rules/planning.md)).

See [docs/agents/README.md](docs/agents/README.md) and [docs/agents/rules/token-quality.md](docs/agents/rules/token-quality.md).

## License

[MIT](LICENSE)
