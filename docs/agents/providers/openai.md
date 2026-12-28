# OpenAI models

Provider config only; [choose the band](../rules/token-quality.md#1-bands).

| Band | Model |
| --- | --- |
| 1 | `openai/gpt-6-luna#medium` |
| 2 | `openai/gpt-6.1-terra#medium` |
| 3 | `openai/gpt-6.2-sol#medium` |
| 4 | `openai/gpt-6.2-sol#high` |
| 5 | `openai/gpt-6.3-astra#medium` |
| 6 | `openai/gpt-6.3-astra#xhigh` |

API rates per 1M (in / out / cache read), up to 272k input:
- `gpt-6-luna`: $0.10 / $0.50 / $0.01.
- `gpt-6.1-terra`: $1.00 / $5.00 / $0.05.
- `gpt-6.2-sol`: $2.00 / $10.00 / $0.10.
- `gpt-6.3-astra`: $8.00 / $40.00 / $0.40.

Override effort with `#variant`. Reserve `#xhigh` for a proven escalation or explicit user request.
