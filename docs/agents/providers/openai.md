# OpenAI models

Provider config only. Choosing a band: [rules](../rules/token-quality.md#1-bands).

| Band | Model | Rate per 1M (in / out / cache read) |
| --- | --- | --- |
| 1 | `openai/gpt-6-luna#max` | $0.10 / $0.50 / $0.01 |
| 2 | `openai/gpt-6.1-terra#medium` | $1.00 / $5.00 / $0.05 |
| 3 | `openai/gpt-6.2-sol#high` | $2.00 / $10.00 / $0.10 |
| 4 | `openai/gpt-6.2-sol#max` | $2.00 / $10.00 / $0.10 |
| 5 | `openai/gpt-6.3-astra#high` | $8.00 / $40.00 / $0.40 |
| 6 | `openai/gpt-6.3-astra#max` | $8.00 / $40.00 / $0.40 |

Override the effort with `#variant`. Rates apply up to 272k input.
