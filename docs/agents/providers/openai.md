# OpenAI models

Provider config mappings only; shared pages name roles only. Routing rules live in [lead.md](../roles/lead.md) and [agent guide](../README.md).

| Role | Model | Default Band | Rate (in / out per 1M) |
| --- | --- | --- | --- |
| lead | `openai/gpt-6.3-astra#medium` | 3 (Top) | $8.00 / $40.00 |
| reviewer | `openai/gpt-6.3-astra#medium` | 3 (Top) | $8.00 / $40.00 |
| worker-big | `openai/gpt-6.3-astra#high` | 3 (Top) | $8.00 / $40.00 |
| worker | `openai/gpt-6.2-sol#high` | 2 (Middle) | $2.00 / $10.00 |
| runner | `openai/gpt-6-luna#medium` | 1 (Cheapest) | $0.10 / $0.50 |
| scout | `openai/gpt-6-luna#low` | 1 (Cheapest) | $0.10 / $0.50 |

Override `band` (`1`/`2`/`3`) or `#variant` (`worker-big` `#xhigh` is default for [SOTA audits](../checklists/sota-audit.md) and hardest/oversized groups); `openai/gpt-6.1-terra#medium` ($1.00 / $5.00) is an optional lighter Band 2 model. Rates apply to <=272k input; cache reads: `gpt-6.3-astra` $0.40, `gpt-6.2-sol` $0.10, `gpt-6.1-terra` $0.05, `gpt-6-luna` $0.01.
