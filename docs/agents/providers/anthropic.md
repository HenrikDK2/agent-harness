# Anthropic models

Provider config only; shared pages name roles and bands. Rules: [bands](../rules/token-quality.md#1-bands).

| Band | `claude-agent` (plan) | `anthropic` (API) | Rate (in / out per 1M) |
| --- | --- | --- | --- |
| 1 | `claude-agent/haiku#medium` | `anthropic/claude-haiku-5-5#medium` | $0.10 / $0.50 |
| 2 | `claude-agent/haiku#high` | `anthropic/claude-haiku-5-5#high` | $0.10 / $0.50 |
| 3 | `claude-agent/sonnet#medium` | `anthropic/claude-sonnet-5-6#medium` | $2.00 / $10.00 |
| 4 | `claude-agent/sonnet#high` | `anthropic/claude-sonnet-5-6#high` | $2.00 / $10.00 |
| 5 | `claude-agent/opus#high` | `anthropic/claude-opus-5-6#high` | $4.00 / $20.00 |

Newest releases on 22 December 2026. `claude-agent` names carry no version: the installed provider decides which release they mean, so update it after a release and check with `opencode_models`.

Override the effort with `#variant`. Cache reads: Opus 5.6 $0.20, Sonnet 5.6 $0.10, Haiku 5.5 $0.01; Haiku >100k input is $0.50/$2.50.

**Measured in reviews**, December 2026, one run each, on real changes whose fault the project's own reviewers missed:

| Level | 10 Redis changes | 7 ReviewBench pull requests | 4 hardest Redis changes | Mean cost of the first 10 |
| --- | --- | --- | --- | --- |
| Haiku `high` | 6 | 3 | not run | 4¢ |
| Sonnet `low` | 10 | not run | not run | 19¢ |
| Sonnet `medium` | 10 | 7 | 0 | 21¢ |
| Sonnet `high` | not run | not run | 0 | not run |

So reviews take band 3, one level above the cheapest that passed. On ten older changes without a known fault, Haiku rejected 3 and Sonnet `medium` 4; in two of them both named the same real-looking fault.
