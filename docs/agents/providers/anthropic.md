# Anthropic models

Provider config mappings only; shared pages name roles only. Routing rules live in [lead.md](../roles/lead.md) and [agent guide](../README.md).

| Role | Band | `claude-agent` (plan) | `anthropic` (API) | Rate (in / out per 1M) |
| --- | --- | --- | --- | --- |
| lead | 3 | `claude-agent/opus#medium` | `anthropic/claude-opus-5-5#medium` | $4.00 / $20.00 |
| worker-top | 3 | `claude-agent/opus#medium` | `anthropic/claude-opus-5-5#medium` | $4.00 / $20.00 |
| reviewer | 3 | `claude-agent/opus#medium` | `anthropic/claude-opus-5-5#medium` | $4.00 / $20.00 |
| worker-big | 2 | `claude-agent/sonnet#xhigh` | `anthropic/claude-sonnet-5-5#xhigh` | $2.00 / $10.00 |
| worker | 2 | `claude-agent/sonnet#high` | `anthropic/claude-sonnet-5-5#high` | $2.00 / $10.00 |
| researcher | 2 | `claude-agent/sonnet#medium` | `anthropic/claude-sonnet-5-5#medium` | $2.00 / $10.00 |
| reviewer-light | 2 | `claude-agent/sonnet#medium` | `anthropic/claude-sonnet-5-5#medium` | $2.00 / $10.00 |
| runner | 1 | `claude-agent/haiku#medium` | `anthropic/claude-haiku-5-5#medium` | $0.10 / $0.50 |
| scout | 1 | `claude-agent/haiku#medium` | `anthropic/claude-haiku-5-5#medium` | $0.10 / $0.50 |
| reviewer-docs | 1 | `claude-agent/haiku#medium` | `anthropic/claude-haiku-5-5#medium` | $0.10 / $0.50 |

Cache reads: Opus 5.5 $0.20, Sonnet 5.5 $0.10, Haiku 5.5 $0.01; Haiku >100k input is $0.50/$2.50.
