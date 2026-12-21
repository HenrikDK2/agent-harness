# Anthropic models

Provider config mappings only; shared pages name roles only. Routing rules live in [lead.md](../roles/lead.md) and [agent guide](../README.md).

| Role | Default Band | `claude-agent` (plan) | `anthropic` (API) | Rate (in / out per 1M) |
| --- | --- | --- | --- | --- |
| lead | 3 | `claude-agent/opus#medium` | `anthropic/claude-opus-5-5#medium` | $4.00 / $20.00 |
| reviewer | 2 | `claude-agent/sonnet#high` | `anthropic/claude-sonnet-5-5#high` | $2.00 / $10.00 |
| worker-big | 3 | `claude-agent/opus#high` | `anthropic/claude-opus-5-5#high` | $4.00 / $20.00 |
| worker | 2 | `claude-agent/sonnet#high` | `anthropic/claude-sonnet-5-5#high` | $2.00 / $10.00 |
| runner | 1 | `claude-agent/haiku#medium` | `anthropic/claude-haiku-5-5#medium` | $0.10 / $0.50 |
| scout | 1 | `claude-agent/haiku#medium` | `anthropic/claude-haiku-5-5#medium` | $0.10 / $0.50 |

Override `band` (`1`/`2`/`2-lite`/`3`; `2-lite` falls back to `sonnet#medium`) or `#variant` (`worker-big` `#xhigh` is default for [SOTA audits](../checklists/sota-audit.md) and hardest/oversized groups). Cache reads: Opus 5.5 $0.20, Sonnet 5.5 $0.10, Haiku 5.5 $0.01; Haiku >100k input is $0.50/$2.50.
