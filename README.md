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

Never edit `.agent-harness/` in a consumer repo (it breaks auto-sync). Put project-specific instructions in:

- Root `AGENTS.md` under `## Project extensions` for short inline rules.
- Optional overlay files (loaded *after* base harness files if present): `docs/agents/rules/project.md`, `docs/agents/roles/<role>.md`, and `docs/agents/checklists/<name>.md`.
- OpenCode: opt in `{file:../docs/agents/...}` lines in your project's `.opencode/opencode.jsonc`.

**Overlays extend, never replace** base harness rules (write project-specific deltas only). Project rules win only on the specific rule they explicitly contradict; all other base rules stay active.

## Layout

| Path | Purpose |
| --- | --- |
| `install.sh` | Idempotent installer and updater |
| `AGENTS.md.template` | Starter root instructions |
| `bin/branch` | Per-branch JSON ledger, contracts, rounds, and metrics |
| `bin/peek` | Bounded file read, search, and outline CLI |
| `bin/check-harness` | Zero-token docs, links, parity, syntax, and test audit |
| `bin/harness-doctor` | Verify checkout, `.opencode/compact` sync, and `bin/branch` shim |
| `bin/sync-harness` | Fail-open `SessionStart` harness updater |
| `.opencode/` | OpenCode agents, permissions, Band router, shell guard, compaction |
| [`docs/README.md`](docs/README.md) | Top-level documentation index (`<docs-index>`) |
| `docs/agents/` | Rules, roles, provider mappings, and checklists |

## Workflow & three-band routing

Inventory, group into cohesive batches with minimal writers, sequence, and assign a band last ([planning](docs/agents/rules/planning.md)):

- **Band 1** (`runner`, `scout`, Band 1 `reviewer`): warm-workspace verification, compiled tests, benchmarks, mechanical/config/docs batches, rebases/merges, lookups, docs reviews.
- **Band 2** (`worker`, `reviewer`, Band 2 `scout`): **default for code and reviews** whenever guidelines are clear and the scope is cohesive enough not to get lost in the sauce (bounded fixes, multi-file features, `<10 s` non-compiling checks, ~5–8 item checkpoints, standard/delta diff reviews, disconfirming research).
- **Band 3** (`lead`, `worker-big`, Band 3 `reviewer`): coordination/integration, **content-gated only** when guidelines are too ambiguous, scope is too sprawling/coupled to hold together cleanly, or a hard trigger applies (security, concurrency, read-only SOTA audits at `#xhigh`, takeovers, or `ESCALATE BAND`).

Workers skip heavy builds; independent `reviewer`s audit immutable `<accepted>..<sha>` diffs in parallel, and one warm-build `runner` batches `<project-gate>`, compiled tests, and benchmarks before landing exact accepted SHAs.

See [docs/README.md](docs/README.md), [docs/agents/README.md](docs/agents/README.md), and [docs/agents/rules/token-quality.md](docs/agents/rules/token-quality.md).

## License

[MIT](LICENSE)
