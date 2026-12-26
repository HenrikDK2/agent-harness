# agent-harness

Shared workflows and tools for coding agents. Built to improve code quality, reduce token usage and speed up development.

## Install

From the root of your Git repository:

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh
```

For OpenCode:

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh -s -- --opencode
```

Pass `--global` to install only the global `~/.gemini` hooks and `~/.config/agent-harness` clone without modifying a repo. Default installs also scaffold `t3.json` and `.agents/skills/grill-me` for T3 Code while preserving custom files. Edit `AGENTS.md` to define your project's rules and commands.

## Update

If the submodule is uninitialized, run `git submodule update --init -- .agent-harness` first.

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh -s -- --update
```

Review the changes and verify with `.agent-harness/bin/agent harness doctor`.

## Documentation

- [Agent guide](docs/agents/README.md)
- [Research, search and verification tools](docs/guides/agent/README.md)
- [All documentation](docs/README.md)

### Claude Code token settings

The installer configures token-saving defaults and preserves custom settings. See [installer source](install.sh).

## License

[PolyForm Noncommercial License 1.0.0](LICENSE)

Copyright (c) 2026 HenrikDK2
