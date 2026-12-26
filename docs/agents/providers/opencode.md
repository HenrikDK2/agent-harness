# OpenCode setup

Configure OpenCode globally in `~/.config/opencode/` (instructions live in the global harness `docs/agents/` and `skills/`). Keep Markdown in `.opencode/` under 20 words.

- **Permissions & prompts (`opencode.jsonc`):** shared push/safety denies live in top-level `permissions`; agents add overrides only. Each `system` loads `rules/shared.md` and `roles/<role>.md`, plus `checklists/code.md` (`worker`, `reviewer`) or `rules/planning.md` (`lead`), with `tool_output` capped at `400` lines / `8000` bytes.
- **Skills & commands:** link `skills/grill-me` into `~/.config/opencode/skills/grill-me` and `.opencode/commands/grill-me.md` into `~/.config/opencode/commands/grill-me.md`.
- **Provider maps (config only):** [Anthropic](anthropic.md), [OpenAI](openai.md), [Google](google.md).
