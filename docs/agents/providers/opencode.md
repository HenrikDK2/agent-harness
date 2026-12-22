# OpenCode setup

Keep Markdown in `.opencode/` or `.claude/` under 20 words (all instructions live in `.agent-harness/docs/agents/` in consuming repos, or `docs/agents/` inside the harness repo).

Follow [Tool use](../rules/shared.md#tool-use). `execute.before` checks the wrapped runner command separately. The context hook trims role schemas; [host limits](../../guides/agent/limits.md) apply.

- **Permissions & prompts (`.opencode/opencode.jsonc`):** shared push/safety denies live in top-level `permissions`; agents add overrides only. Each `system` prepends `rules/shared.md`, `rules/shared-shell.md` (shell roles), `rules/planning.md` (`lead`), `roles/<role>.md`, and `providers/opencode.md` (`lead`).
- **Claude Code:** `CLAUDE.md -> AGENTS.md` (or `.claude/CLAUDE.md` -> `@../AGENTS.md`).
- **Provider maps:** [Anthropic](anthropic.md), [OpenAI](openai.md), [Google](google.md) (config-only).
- **Harness plugin (`.opencode/compact/`, id `agent-compact`):** masks verified host text with [record IDs](../../guides/agent/capture.md), archives to `target/agent-records/`, [inspection guard](../../guides/agent/limits.md), band routing (`HARNESS_PROVIDER`, or auto-detected strictly from the lead session model when unset) with quota failover and `routes.jsonl` logging, 3x/5x failing-loop and unchanged-read guards, `steps.jsonl` telemetry, and compaction at `90_000` (Haiku) / `THRESHOLD = 200_000`.
