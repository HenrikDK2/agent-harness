# Google models

Provider config only; [choose the band](../rules/token-quality.md#1-bands).

| Band | `google-ai-plan` | `google-hybrid` (plan + API) | `google` (API only) |
| --- | --- | --- | --- |
| 1 | `google-ai-plan/gemini-3.5-flash-lite#high` | `google/gemini-helium#low` | `google/gemini-helium#low` |
| 2 | `google-ai-plan/gemini-4-neon#low` | `google/gemini-helium#medium` | `google/gemini-helium#medium` |
| 3 | `google-ai-plan/gemini-4-neon#medium` | `google/gemini-helium#high` | `google/gemini-helium#high` |
| 4 | `google-ai-plan/gemini-4-neon#high` | `google/gemini-helium#xhigh` | `google/gemini-helium#xhigh` |
| 5 | `google-ai-plan/gemini-4-neon#xhigh` | `google-ai-plan/gemini-4-neon#high` | `google/gemini-4-neon#high` |
| 6 | `google-ai-plan/gemini-4-neon#xhigh` (fresh agent) | `google-ai-plan/gemini-4-neon#xhigh` | `google/gemini-4-neon#xhigh` |

- Prefer `google-hybrid`: the plan has no `gemini-helium` in OpenCode.
- Check what `gemini-3.5-flash-lite` returns before relying on it.
- Override the effort with `#variant`.
- **Antigravity `/swarm`:** `swarm(action="add")` inherits the coordinator's model if `model` is omitted. Always pass an explicit band model (`swarm(action="models")`, Helium when listed). When multiple providers or model families are enabled ([T3 Code](t3code.md) or `claude-*` in `swarm`), still alternate providers between implementers and reviewers instead of running both on Gemini.
  - Skip `[stall]` wakeups for workers running an active build or test shell.

API rates per 1M (in / out / cache read):
- `gemini-4-neon`: $3.00 / $15.00 / $0.15.
- `gemini-helium`: $1.50 / $7.50 / $0.075.
- `gemini-3.8-flash` (unused): $0.75 / $3.75 / $0.075; doubles in January 2027.
- `gemini-3.5-flash-lite`: $0.30 / $2.50 / $0.03.
