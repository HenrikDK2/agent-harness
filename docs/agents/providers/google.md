# Google models

Provider config only; shared pages name roles and bands. Rules: [bands](../rules/token-quality.md#1-bands).

Not tested here. Each band has the cheapest model and effort whose published score is at least that of the band's Claude model, so these are estimates. Newest releases on 22 December 2026.

| Band | `google-ai-plan` | `google-hybrid` (plan + API) | `google` (API only) |
| --- | --- | --- | --- |
| 1 | `google-ai-plan/gemini-3.5-flash-lite#high` | `google/gemini-helium#low` | `google/gemini-helium#low` |
| 2 | `google-ai-plan/gemini-4-neon#low` | `google/gemini-helium#medium` | `google/gemini-helium#medium` |
| 3 | `google-ai-plan/gemini-4-neon#medium` | `google/gemini-helium#high` | `google/gemini-helium#high` |
| 4 | `google-ai-plan/gemini-4-neon#high` | `google/gemini-helium#xhigh` | `google/gemini-helium#xhigh` |
| 5 | `google-ai-plan/gemini-4-neon#xhigh` | `google-ai-plan/gemini-4-neon#high` | `google/gemini-4-neon#high` |

- Scores: Artificial Analysis Intelligence Index 5.1 per effort, December 2026. Haiku 5.5 `medium` 22, `high` 26; Sonnet 5.6 `medium` 49, `high` 54. Helium `low` 25, `medium` 40, `high` 50, `xhigh` 55; Neon `low` 39, `medium` 51, `high` 57.
- Flash-Lite has no score there and is weaker than Haiku elsewhere. It is band 1 on the plan only because the plan has nothing between it and Neon: check what it returns.
- `gemini-helium` is on the API only. Prefer `google-hybrid`.
- **API rates (in / out / cache read per 1M):** `gemini-4-neon` $3.00 / $15.00 / $0.15; `gemini-helium` $1.50 / $7.50 / $0.075; `gemini-3.8-flash` $0.75 / $3.75 / $0.075 (unused; double from January 2027); `gemini-3.5-flash-lite` $0.30 / $2.50 / $0.03.
- **Antigravity `/swarm`:** `swarm(action="add")` uses the coordinator's model when `model` is omitted. Call `swarm(action="models")` first and always pass the model of the band.
