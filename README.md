# agent-harness

A reusable multi-agent coding harness for repositories that use AI coding assistants (OpenCode, Claude Code, Antigravity/Gemini, Codex, etc.). It gives your repo shared rules, specialized agent roles, bounded CLI tools, and optional workflows so agents stay disciplined, review each other's work, and don't burn expensive model tokens on routine tasks.

## Why use it?

Without structure, coding agents tend to:
- Use expensive frontier models for trivial lookups, doc edits, and test runs
- Reimplement existing features instead of reusing what is already in the repo
- Skip reading project rules or stop early during reviews
- Waste context on giant command outputs

`agent-harness` solves this with:
- **Right-sized models (3 bands):** cheap models handle lookups, builds, and routine docs; mid-tier models are the default for coding and review; top-tier models are reserved for coordination, ambiguous/coupled work, security, concurrency, and takeovers.
- **Separation of roles:** the top-level **lead** plans and coordinates, **workers** write code, **reviewers** audit diffs without editing, **runners** run builds/tests in a warm workspace, and **scouts** do read-only research.
- **Token hygiene:** bounded file inspection (`bin/peek`), tool-output masking, automatic compaction before context gets too expensive, and lazy-loaded workflows that only cost tokens when you invoke them.
- **Strict provider routing:** subagents stay on your active provider by default instead of silently falling back to another vendor's quota.

## Quickstart

Install it into any repository (adds `.agent-harness` as a submodule, creates `AGENTS.md` and `CLAUDE.md`, installs `bin/branch` and `bin/peek` shims, and wires `SessionStart` hooks):

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh
```

Include the OpenCode config and plugin (`.opencode/`):

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh -s -- --opencode
```

Update an existing installation (pulls the latest harness and syncs `.opencode/compact/` if present):

```sh
.agent-harness/install.sh --update
```

Or install globally in `${XDG_CONFIG_HOME:-~/.config}/agent-harness`:

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh -s -- --global
```

After installing, open your new `AGENTS.md` and fill in the project placeholders (`<project>`, `<verify-cmd>`, `<project-gate>`, `<base-branch>`, `<architecture-doc>`, `<quality-gates>`, `<docs-index>`, `<protected-paths>`).

### Auto-sync hook

`install.sh` registers a `SessionStart` hook (`bin/sync-harness`) in `.agents/hooks.json`, `.claude/settings.json`, and the OpenCode plugin. On fresh lead sessions it quietly fast-forwards `.agent-harness` (when clean) and, in plain-text mode, prints the list of available lazy-loaded workflows. Set `AGENT_HARNESS_NO_SYNC=1` to skip the `git pull` (plain-text mode still prints the workflow list; subagents skip both).

## Built-in workflows

Workflows are **lazy-loaded** — they are never preloaded into the lead's prompt and never start automatically. Every workflow asks how many rounds to run before starting (default: **unlimited**).

| Workflow | What it does | Default mode |
| --- | --- | --- |
| [Bugs & Performance](docs/agents/workflows/bugs-and-perf.md) | Runs parallel code auditors + research to find bugs, reliability/security issues, and performance wins, then fixes and verifies them. | Autonomous rounds (`audit+research+fix+verify`) |
| [Architecture Drift & Duplication](docs/agents/workflows/architecture-drift.md) | Maps your stack deterministically and audits layer seams for duplicated code, bypassed facades, and inconsistent integrations. | `report-only` (approve clusters before fixing) |
| [Dev Loop Speed](docs/agents/workflows/dev-speed.md) | Measures and speeds up CI, tests, compile times, internal tools, and lint/checks without changing final verdicts or release optimization. | Autonomous rounds (`optimize+verify`) |

## Customizing per project

**Never edit `.agent-harness/` directly** in a consuming repo (that breaks auto-sync). Instead, put project-specific rules in:
- Root `AGENTS.md` for short inline rules and project bindings
- Optional overlays under `docs/agents/` (loaded *after* the base harness docs):
  - `docs/agents/rules/project.md`
  - `docs/agents/roles/<role>.md`
  - `docs/agents/checklists/<name>.md`
- OpenCode: opt into overlays via `{file:../docs/agents/...}` in your repo's `.opencode/opencode.jsonc`.

Overlays **extend** base rules; they only override the base harness on explicit contradictions.

## Roles & model routing

| Role | Default band | Purpose |
| --- | --- | --- |
| **lead** | Band 3 (Top) | Plans, groups work, dispatches agents, handles escalations, integrates accepted commits, and pushes branches. |
| **worker** | Band 2 (Middle) | Default for coding: cohesive features, bug fixes, refactors, scoped tests, and docs. |
| **worker-big** | Band 3 (Top) | Used only when warranted: ambiguous or coupled scope, security boundaries, concurrency, SOTA audits, or escalated takeovers. |
| **reviewer** | Band 2 (Middle) | Read-only diff reviewer. Issues `ACCEPT`, `REJECT`, `ESCALATE BAND`, or `ESCALATE EVIDENCE`. |
| **runner** | Band 1 (Cheapest) | Runs builds, tests, gates, benchmarks, and mechanical doc/config edits in the warm workspace. |
| **scout** | Band 1 (Cheapest) | Read-only research and primary-source lookups (Band 2 for disconfirming research). |

In OpenCode, the `.opencode/compact/` plugin auto-detects the lead session's provider when `HARNESS_PROVIDER` is unset and pins subagents strictly to that provider. You can override this with `HARNESS_PROVIDER` and `HARNESS_FALLBACK_ORDER`.

Model mappings live in:
- [Anthropic](docs/agents/providers/anthropic.md)
- [OpenAI](docs/agents/providers/openai.md)
- [Google](docs/agents/providers/google.md)
- [OpenCode setup](docs/agents/providers/opencode.md)

## Repository layout

| Path | Purpose |
| --- | --- |
| `install.sh` | Idempotent installer and updater |
| `AGENTS.md.template` | Starter `AGENTS.md` copied into consuming repos |
| `bin/branch` | Per-branch JSON ledger for contracts, review rounds, and token metrics |
| `bin/peek` | Bounded `read`, `find`, and `outline` CLI (capped at 400 lines / 8,000 bytes) |
| `bin/sync-harness` | Fail-open `SessionStart` updater and lazy workflow lister |
| `bin/harness-doctor` | Checks `.agent-harness` state, `.opencode/compact/` sync, and `bin/branch` shim |
| `bin/check-harness` | Repo self-check: shell syntax, plugin tests, doc links, word caps, parity, whitespace/EOF, and CLI smoke tests |
| `.opencode/` | OpenCode agent config, Band router, shell guard, compaction, and telemetry plugin |
| `docs/agents/` | Rules, roles, checklists, workflows, and provider model tables |

## Documentation

- [Documentation index](docs/README.md) — full list of docs in this repository
- [Agent guide](docs/agents/README.md) — role matrix, flow, and hard limits
- [Token and quality rules](docs/agents/rules/token-quality.md) — routing bands, design gates, and verification hygiene

## License

[MIT](LICENSE)
