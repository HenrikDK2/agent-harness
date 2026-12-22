# OpenAI models

Provider config only; shared pages name roles and bands. Rules: [bands](../rules/token-quality.md#1-bands).

Not tested here. Each band has the weakest model whose published scores match the Claude model of that band, so these are estimates.

| Band | Model | Closest Claude model | Rate (in / out per 1M) |
| --- | --- | --- | --- |
| 1 | `openai/gpt-6-luna#medium` | Haiku, somewhat weaker | $0.10 / $0.50 |
| 2 | `openai/gpt-6.1-terra#medium` | between Haiku and Sonnet | $1.00 / $5.00 |
| 3 | `openai/gpt-6.2-sol#medium` | Sonnet `medium` | $2.00 / $10.00 |
| 4 | `openai/gpt-6.2-sol#high` | Sonnet `medium` to `high` | $2.00 / $10.00 |
| 5 | `openai/gpt-6.3-astra#high` | Sonnet `high` or better | $8.00 / $40.00 |

Published scores behind this, December 2026, Terminal-Bench 4.1 / FrontierCode 2.0: Sonnet 5.6 67.9 / 47 (`medium`), Astra 67.3 / 44, Sol about 60 / 44, Terra 53 / none. Terminal-Bench 4.0: Haiku 5.5 39, Luna 16. Astra costs four times as much as Sol for about the same FrontierCode score, so it starts at band 5.

Rates apply to <=272k input; cache reads: `gpt-6.3-astra` $0.40, `gpt-6.2-sol` $0.10, `gpt-6.1-terra` $0.05, `gpt-6-luna` $0.01.
