# Anthropic models

Provider config only; [choose the band](../rules/token-quality.md#1-bands).

| Band | `claude-agent` (plan) | `anthropic` (API) |
| --- | --- | --- |
| 1 | `claude-agent/haiku#medium` | `anthropic/claude-haiku-5-5#medium` |
| 2 | `claude-agent/haiku#high` | `anthropic/claude-haiku-5-5#high` |
| 3 | `claude-agent/sonnet#medium` | `anthropic/claude-sonnet-5-6#medium` |
| 4 | `claude-agent/sonnet#high` | `anthropic/claude-sonnet-5-6#high` |
| 5 | `claude-agent/sonnet#xhigh` | `anthropic/claude-sonnet-5-6#xhigh` |
| 6 | `claude-agent/opus#high` | `anthropic/claude-opus-5-6#high` |

API rates per 1M (in / out / cache read):
- haiku: $0.10 / $0.50 / $0.01; above 100k input, $0.50 / $2.50.
- sonnet: $2.00 / $10.00 / $0.10.
- opus: $4.00 / $20.00 / $0.20.

- In Claude Code, configure global `~/.claude/settings.json` with a 300k local compaction window (400k in cloud; Haiku 90k), `SessionStart`/`SubagentStart` hooks (`agent harness sync`), `PreToolUse` Bash hook (`agent harness guard`), and unused tool denies. Spawn `scout`, `reviewer` and `runner` with that `subagent_type` if defined in `~/.claude/agents/`.
- Override effort with `#variant`.
- `claude-agent` names follow the installed provider: update them after a model release and check with `opencode_models`.
