# agent-harness

Shared rules for coding agents. Set them up once, then add your own project rules in `AGENTS.md`.

## Install

Run this from the root of your Git repo:

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh
```

For OpenCode, replace `| sh` with `| sh -s -- --opencode` to install its config and plugin too.

Open `AGENTS.md` and fill in the project details, including how to build and test. Put local rules there instead of editing `.agent-harness/`.

To update:

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh -s -- --update
```

Use the command above even on ce10b20: its local updater keeps running old code after pulling. The current installer adds `bin/agent`, retires only the generated `bin/peek`, and migrates the stock OpenCode config. Review reported rules for custom configs, keep stricter denials, and restart OpenCode. Custom shims stay yours; use `.agent-harness/bin/agent` if needed.

## How it works

The installer adds the shared rules under `.agent-harness/`. Agents read those rules alongside yours. For larger tasks, a lead agent plans the work, workers make changes, and separate agents review and test them.

You can also ask for a [bug and performance pass](docs/agents/workflows/bugs-and-perf.md), an [architecture check](docs/agents/workflows/architecture-drift.md), or a [faster build and test loop](docs/agents/workflows/dev-speed.md). These run only when requested.

See [bin/agent](docs/guides/agent/README.md) for search and test logs, [docs](docs/README.md) for the full guide and [installer options](install.sh) for global setup.

Copyright (c) 2026 HenrikDK2 · [PolyForm Noncommercial License 1.0.0](LICENSE)
