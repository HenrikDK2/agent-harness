# Google models

Provider config mappings only; shared pages name roles only. Routing rules live in [lead.md](../roles/lead.md) and [agent guide](../README.md).

`gemini-4-neon` is only available under `google-ai-plan` (not `google` API). `google/gemini-helium` and `google/gemini-3.8-flash` are GA on the `google` API.

| Role | Default Band | `google-ai-plan` | `google-hybrid` (plan + API) | `google` (API only) |
| --- | --- | --- | --- | --- |
| lead | 3 | `google-ai-plan/gemini-4-neon#medium` | `google-ai-plan/gemini-4-neon#medium` | `google/gemini-helium#medium` |
| reviewer | 3 | `google-ai-plan/gemini-4-neon#high` | `google-ai-plan/gemini-4-neon#high` | `google/gemini-helium#high` |
| worker | 2 | `google-ai-plan/gemini-4-neon#medium` | `google/gemini-helium#high` | `google/gemini-helium#high` |
| runner | 1 | `google-ai-plan/gemini-3.5-flash-lite#medium` | `google/gemini-3.5-flash-lite#medium` | `google/gemini-3.5-flash-lite#medium` |
| scout | 1 | `google-ai-plan/gemini-3.5-flash-lite#low` | `google/gemini-3.5-flash-lite#low` | `google/gemini-3.5-flash-lite#low` |

- **API rates (in / out / cache read per 1M):** `google/gemini-helium` $1.50 / $7.50 / $0.075 (`minimal`–`xhigh`); `google/gemini-3.8-flash` $0.75 / $3.75 / $0.075 (`low`–`high`, optional cheap Band 2); `google/gemini-3.5-flash-lite` $0.30 / $2.50 / $0.03 (`minimal`–`high`).
- **Plan variants:** `google-ai-plan/gemini-4-neon` (`low`–`xhigh`); keep Band 1 on `flash-lite`, default Band 2 to `neon#medium` (or `helium` in `google-hybrid`), and reserve `#high`/`#xhigh` for Band 3 or big groups.
