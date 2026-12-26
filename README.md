# agent-harness

Shared rules, skills, and a small bounded CLI for coding agents. Set it up once globally so you never have to copy harness files into your repositories.

## What's inside

- **Rules & workflows** (`docs/agents/`): role prompts, checklists, and provider model maps.
- **`agent` CLI** (`bin/agent`): fast, token-safe `read`, `find`, and `outline` (capped at 400 lines / 8 KB), plus `harness` hooks (`sync`, `guard`, `doctor`).
- **Skills** (`skills/`): reusable skills like `/grill-me`.

## Setup

Clone this repo globally (for example to `~/.config/agent-harness`) or pin it in your dotfiles / Nix flake, then:

1. **Add `agent` to your `PATH`:**
   ```sh
   ln -s ~/.config/agent-harness/bin/agent ~/.local/bin/agent
   ```
2. **Wire the hosts you use globally:**

   | Host | What to wire |
   | --- | --- |
   | **Claude Code** | `~/.claude/settings.json` hooks (`agent harness sync`, `--subagent`, `guard`) & `~/.claude/agents/` |
   | **OpenCode** | `~/.config/opencode/opencode.jsonc`, `commands/grill-me.md`, `skills/grill-me` |
   | **Gemini / Antigravity** | `~/.gemini/config/hooks.json` (`agent harness sync --json`) |
   | **Codex / T3 Code** | `~/.agents/hooks.json` (`agent harness sync --json`) & `~/.agents/skills/grill-me` |

3. **Verify from any directory:**
   ```sh
   agent harness doctor
   ```

Your project repos stay clean. If a project needs custom build/test commands, drop an optional `AGENTS.md` in its root (see [AGENTS.md.template](AGENTS.md.template)).

## Docs

- [Agent guide](docs/agents/README.md) — roles, rules, checklists, and providers
- [CLI guide](docs/guides/agent/README.md) — `agent read`, `find`, `outline`, and `harness`
- [All docs](docs/README.md)

## License

[PolyForm Noncommercial License 1.0.0](LICENSE) — Copyright (c) 2026 HenrikDK2
