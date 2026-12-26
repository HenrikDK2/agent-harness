# agent-harness

Global-only shared workflows, rules, skills, and bounded CLI tools for coding agents. Designed to be installed once globally (for example via dotfiles / Home Manager) with zero per-repository scaffolding.

## Global Setup

Clone or pin this repository globally (e.g. `~/.config/agent-harness` or a Nix flake input) and wire what you use in your dotfiles:

- **CLI:** symlink `bin/agent` onto `$PATH` (e.g. `~/.local/bin/agent -> ~/.config/agent-harness/bin/agent`).
- **Claude Code (`~/.claude/`):** wire `SessionStart` (`agent harness sync`), `SubagentStart` (`agent harness sync --subagent`), and `PreToolUse` on `Bash` (`agent harness guard`) in `~/.claude/settings.json`, plus role agents (`reviewer`, `scout`, `runner`) in `~/.claude/agents/`.
- **OpenCode (`~/.config/opencode/`):** link/render `.opencode/opencode.jsonc` with `{file:<harness>/docs/agents/...}`, `.opencode/commands/grill-me.md`, and `skills/grill-me`.
- **Gemini / Antigravity (`~/.gemini/config/hooks.json`):** wire `SessionStart` to `agent harness sync --json`.
- **Codex / T3 Code (`~/.agents/`):** wire `SessionStart` in `~/.agents/hooks.json` (`agent harness sync --json`) and link `skills/grill-me` into `~/.agents/skills/grill-me`.

Verify your global setup from any directory with:

```sh
agent harness doctor
```

Repositories remain untouched. Optionally add a small `AGENTS.md` (see [AGENTS.md.template](AGENTS.md.template)) to bind project-specific build/test commands.

## Documentation

- [Agent guide](docs/agents/README.md)
- [agent CLI guide](docs/guides/agent/README.md)
- [All documentation](docs/README.md)

## License

[PolyForm Noncommercial License 1.0.0](LICENSE)

Copyright (c) 2026 HenrikDK2
