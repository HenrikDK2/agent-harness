# agent-harness

Reusable multi-agent coding harness with three-band cascade routing, pipelined diff-only review, warm-build runner verification, checklists, an OpenCode compaction/routing plugin, and a branch ledger CLI.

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

`install.sh` wires a `SessionStart` auto-sync hook (`.agents/hooks.json`, `.claude/settings.json`, OpenCode plugin) so fresh lead sessions pull updates automatically; set `AGENT_HARNESS_NO_SYNC=1` to disable.

## Layout

| Path | Purpose |
| --- | --- |
| `install.sh` | Idempotent installer and updater |
| `AGENTS.md.template` | Starter root instructions |
| `bin/branch` | Per-branch JSON ledger, contracts, rounds, and metrics CLI |
| `bin/peek` | Bounded file read, search, and outline CLI |
| `bin/check-harness` | Zero-token audit for docs, links, parity, shell syntax, and tests |
| `bin/harness-doctor` | Verify `.agent-harness` checkout, `.opencode/compact` sync, and `bin/branch` shim |
| `bin/sync-harness` | Fail-open `SessionStart` harness updater |
| `.opencode/` | OpenCode agents, permissions, Band router, shell guard, and compaction plugin |
| `docs/agents/` | Rules, roles, provider mappings, and checklists |

## Workflow & three-band routing

Work is inventoried, grouped into large cohesive batches with the fewest useful writers, sequenced, and assigned to a model band last ([docs/agents/rules/planning.md](docs/agents/rules/planning.md)):

- **Band 1** (`runner`, `scout`, Band 1 `reviewer`): warm-workspace integration verification, compiled tests, benchmarks, mechanical/config/docs batches, rebases/merges, primary-source lookups, and docs-only reviews.
- **Band 2** (`worker`, Band 2 `scout`/`reviewer`): **default for code** (bounded fixes and large multi-item cohesive batches with `<10 s` non-compiling checks and ~5–8 item checkpoints), disconfirming research, and small/delta reviews.
- **Band 3** (`lead`, `worker-big`, Band 3 `reviewer`): coordination/integration, **trigger-only** heavy workers (multi-module/state-machine redesign, ambiguous root cause, security boundaries, concurrency, takeovers), and one-pass deep diff reviews (`ACCEPT` / `REJECT` / `ESCALATE BAND` / `ESCALATE EVIDENCE`).

Workers stay off heavy builds and cold-compiling worktrees; independent diff-only `reviewer`s audit immutable `<accepted>..<sha>` ranges in parallel, and one warm-build `runner` batches `<project-gate>`, compiled tests, and comparable base/candidate benchmarks before landing exact accepted SHAs.

See [docs/agents/README.md](docs/agents/README.md) and [docs/agents/rules/token-quality.md](docs/agents/rules/token-quality.md).

## License

[MIT](LICENSE)
