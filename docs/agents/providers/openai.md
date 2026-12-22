# OpenAI models

Provider config only; shared pages name roles and bands. Rules: [bands](../rules/token-quality.md#1-bands).

Not tested here. Each band has the cheapest model and effort whose published score is at least that of the band's Claude model, so these are estimates. Newest release of each family on 22 December 2026.

| Band | Model | Closest Claude model | Rate (in / out per 1M) |
| --- | --- | --- | --- |
| 1 | `openai/gpt-6-luna#max` | Haiku `medium` | $0.10 / $0.50 |
| 2 | `openai/gpt-6.1-terra#medium` | Haiku `high` or better | $1.00 / $5.00 |
| 3 | `openai/gpt-6.2-sol#high` | Sonnet `medium` | $2.00 / $10.00 |
| 4 | `openai/gpt-6.2-sol#max` | Sonnet `high` | $2.00 / $10.00 |
| 5 | `openai/gpt-6.3-astra#high` | Sonnet `high` or better | $8.00 / $40.00 |

Scores: Artificial Analysis Intelligence Index 5.1 per effort, December 2026. Haiku 5.5 `medium` 22, `high` 26; Sonnet 5.6 `medium` 49, `high` 54. Luna `medium` 16, `xhigh` 21, `max` 24; Terra `low` 25, `medium` 34; Sol `medium` 48, `high` 51, `max` 54.

Rates apply to <=272k input; cache reads: `gpt-6.3-astra` $0.40, `gpt-6.2-sol` $0.10, `gpt-6.1-terra` $0.05, `gpt-6-luna` $0.01.
