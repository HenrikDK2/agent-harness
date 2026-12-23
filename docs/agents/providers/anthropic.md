# Anthropic models

Provider config only. Choosing a band: [rules](../rules/token-quality.md#1-bands).

| Band | `claude-agent` (plan) | `anthropic` (API) | Rate per 1M (in / out / cache read) |
| --- | --- | --- | --- |
| 1 | `claude-agent/haiku#medium` | `anthropic/claude-haiku-5-5#medium` | $0.10 / $0.50 / $0.01 |
| 2 | `claude-agent/haiku#high` | `anthropic/claude-haiku-5-5#high` | $0.10 / $0.50 / $0.01 |
| 3 | `claude-agent/sonnet#medium` | `anthropic/claude-sonnet-5-6#medium` | $2.00 / $10.00 / $0.10 |
| 4 | `claude-agent/sonnet#high` | `anthropic/claude-sonnet-5-6#high` | $2.00 / $10.00 / $0.10 |
| 5 | `claude-agent/sonnet#xhigh` | `anthropic/claude-sonnet-5-6#xhigh` | $2.00 / $10.00 / $0.10 |
| 6 | `claude-agent/opus#high` | `anthropic/claude-opus-5-6#high` | $4.00 / $20.00 / $0.20 |

- In Claude Code, `install.sh` sets a 200k compaction window for the lead and sub-agents, and turns off unused tools ([settings](../../../README.md#claude-code-token-settings)).
- Claude Code: spawn `scout`, `reviewer` and `runner` with that `subagent_type` if defined.
- Override the effort with `#variant`.
- Haiku above 100k input costs $0.50 / $2.50.
- `claude-agent` names follow the installed provider: update it after a model release and check with `opencode_models`.
