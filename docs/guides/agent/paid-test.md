# Paid test plan

**No paid run was made.** Test A ran on plan usage instead. B and C have not run.

## Test A: no win

Do tasks cost less with the new commands? 48 blind agents answered four tasks three times each on `5e0ebef` and `fda9183`: explain a function and its callers, fix a two-file bug, query a CSV, find a setting's default. They ran outside the harness, so without the plugin or the 8,000-byte cut. Costs are estimates: measured tokens at list prices.

| Old → new, 12 runs each | Correct | Mean steps | Median cost |
|---|---|---|---|
| Sonnet | 12 → 12 | 5.2 → 5.8 | 0% |
| Haiku | 12 → 11 | 9.1 → 9.5 | +6% |

A win needed 10% lower cost. New commands were used in 11 of 12 Sonnet runs and 5 of 12 Haiku runs.

## Not run

| Test | Question | Runs | Estimate |
|---|---|---|---|
| B. Keep-warm | Does a ping keep the prefix cached through a 12-minute pause? | 3 repeats × 2 arms on Opus | $2.30 |
| C. One-hour cache | Does the prefix survive a 20-minute pause, and is the request accepted? | 3 repeats × 2 arms on Opus | $2.60 |

- API key in its own workspace with a spend limit, provider `anthropic`. Plan logins hide real charges. **Hard limit: $10.**
- Build 40,000 tokens of context in three steps, pause, then ask a question. B turns on `warming`; C sets `cache.ttl` to `1h`. The other arm changes nothing. Arms alternate.
- **Win:** in all three repeats the first request after the pause reads at least 90% of the earlier prefix from cache, and total cost is lower.
- End a run at $1.50 or 40 steps. Report unfinished runs.

A win makes the setting a recommendation, and a default only if `bin/branch metrics --tools` shows enough pauses:

- 30 minutes of keep-warm costs up to 7 pings: 29% of one rewrite. It pays if you return in time after at least 3 of 10 long pauses.
- The one-hour cache makes every write 60% dearer. It pays if pauses of 5 to 60 minutes rewrite at least 63% as many tokens as are otherwise written.

**Needed from you:** approval of B and C, and an `api.anthropic.com` key.
