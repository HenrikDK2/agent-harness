# Anthropic models

Provider config only; shared pages name roles and bands. Rules: [bands](../rules/token-quality.md#1-bands).

| Band | `claude-agent` (plan) | `anthropic` (API) | Rate (in / out per 1M) |
| --- | --- | --- | --- |
| 1 | `claude-agent/haiku#medium` | `anthropic/claude-haiku-5-5#medium` | $0.10 / $0.50 |
| 2 | `claude-agent/haiku#high` | `anthropic/claude-haiku-5-5#high` | $0.10 / $0.50 |
| 3 | `claude-agent/sonnet#medium` | `anthropic/claude-sonnet-5-6#medium` | $2.00 / $10.00 |
| 4 | `claude-agent/sonnet#high` | `anthropic/claude-sonnet-5-6#high` | $2.00 / $10.00 |
| 5 | `claude-agent/opus#high` | `anthropic/claude-opus-5-6#high` | $4.00 / $20.00 |

Override the effort with `#variant`. Cache reads: Opus 5.6 $0.20, Sonnet 5.6 $0.10, Haiku 5.5 $0.01; Haiku >100k input is $0.50/$2.50.
