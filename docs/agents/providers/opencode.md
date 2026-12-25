# OpenCode setup

Keep Markdown in `.opencode/` or `.claude/` under 20 words; instructions live in `docs/agents/` (`.agent-harness/docs/agents/` in consuming repos) or `skills/`, linked from `.opencode/skills/`.

Follow [Tool use](../rules/shared.md#tool-use) and the [host limits](../../guides/agent/limits.md). `execute.before` checks the wrapped runner command separately; the context hook trims role schemas.

- **Permissions & prompts (`.opencode/opencode.jsonc`):** shared push/safety denies live in top-level `permissions`; agents add overrides only. Each `system` loads `rules/shared.md`, `roles/<role>.md`, plus `checklists/code.md` (`lead`, `worker`, `reviewer`); `lead` also `rules/planning.md` and `providers/opencode.md`.
- **Claude Code:** `CLAUDE.md -> AGENTS.md` (or `.claude/CLAUDE.md` -> `@../AGENTS.md`).
- **Provider maps (config only):** [Anthropic](anthropic.md), [OpenAI](openai.md), [Google](google.md).
- **Harness plugin (`.opencode/compact/`, id `agent-compact`):**
  - Masks verified host text with [record IDs](../../guides/agent/capture.md), archived in `target/agent-records/`.
  - Routes bands through `HARNESS_PROVIDER`, else the lead session model's provider, with quota failover; logs `routes.jsonl`.
  - Guards [inspection commands](../../guides/agent/limits.md), 3x/5x failing loops and unchanged reads.
  - Logs `steps.jsonl`; compacts at `300_000` (`400_000` in the cloud), but below the price limits at `90_000` (Haiku) and `250_000` (GPT, unknown models). Read costs with `bin/branch metrics` ([cache](../../guides/agent/cache.md)).
