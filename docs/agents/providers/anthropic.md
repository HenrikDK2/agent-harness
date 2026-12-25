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

- In Claude Code, `install.sh` sets a 400k compaction window for the cloud; the start hook sets 300k on your own machine. Haiku gets 100k. It also turns off unused tools ([settings](../../../README.md#claude-code-token-settings)). Spawn `scout`, `reviewer` and `runner` with that `subagent_type` if defined.
- Override effort with `#variant`.
- `claude-agent` names follow the installed provider: update them after a model release and check with `opencode_models`.
