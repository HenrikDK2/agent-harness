# Google models

Provider config only; shared pages name roles and bands. Rules: [bands](../rules/token-quality.md#1-bands).

Not tested here. Each band has the weakest model whose published scores match the Claude model of that band, so these are estimates.

| Band | `google-ai-plan` | `google-hybrid` (plan + API) | `google` (API only) |
| --- | --- | --- | --- |
| 1 | `google-ai-plan/gemini-3.5-flash-lite#medium` | `google/gemini-3.5-flash-lite#medium` | `google/gemini-3.5-flash-lite#medium` |
| 2 | `google-ai-plan/gemini-4-neon#low` | `google/gemini-helium#low` | `google/gemini-helium#low` |
| 3 | `google-ai-plan/gemini-4-neon#medium` | `google/gemini-helium#medium` | `google/gemini-helium#medium` |
| 4 | `google-ai-plan/gemini-4-neon#high` | `google/gemini-helium#high` | `google/gemini-helium#high` |
| 5 | `google-ai-plan/gemini-4-neon#xhigh` | `google-ai-plan/gemini-4-neon#high` | `google/gemini-helium#xhigh` |

- Published scores behind this, December 2026, Terminal-Bench 4.1 / FrontierCode 2.0: Sonnet 5.6 67.9 / 47 (`medium`), Neon 65.2 / 46, Helium about 61 / 37. Terminal-Bench 4.0: Haiku 5.5 39, 3.8 Flash 19, so Flash is too weak for band 2.
- `gemini-4-neon` exists on the plan only, `gemini-helium` and `gemini-3.8-flash` on the API only. Prefer `google-hybrid`.
- **API rates (in / out / cache read per 1M):** `google/gemini-helium` $1.50 / $7.50 / $0.075 (`minimal`–`xhigh`); `google/gemini-3.8-flash` $0.75 / $3.75 / $0.075 (`low`–`high`, unused by default); `google/gemini-3.5-flash-lite` $0.30 / $2.50 / $0.03 (`minimal`–`high`).
- **Antigravity `/swarm`:** `swarm(action="add")` uses the coordinator's model when `model` is omitted. Call `swarm(action="models")` first and always pass the model of the band.
