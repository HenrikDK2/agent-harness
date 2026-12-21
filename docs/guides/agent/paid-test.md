# Paid test plan

**Not approved, not run.** Costs are estimates from list prices.

## What it settles

| Test | Question | Runs | Estimate |
|---|---|---|---|
| A. New commands | Do models use `around`, `data`, `find -C` and multi-file `read`, and do tasks cost less? | 4 tasks × 3 repeats × 2 arms on Sonnet, the same on Haiku: 48 | $7.20 |
| B. Keep-warm | Does a ping keep the prefix cached through a 12-minute pause? | 3 repeats × 2 arms on Opus: 6 | $2.30 |
| C. One-hour cache | Does the prefix survive a 20-minute pause, and is the request accepted? | 3 repeats × 2 arms on Opus: 6 | $2.60 |

Expected total: $12.10. **Hard limit: $20.**

## Setup

- API key in its own workspace with a $20 spend limit, provider `anthropic`. Plan logins hide real charges.
- Each run starts in a fresh clone. Arms alternate.
- A compares commit `5e0ebef` with current `main`. Tasks: explain a function and its callers; fix a two-file bug; answer from a CSV; find a setting's default. Expected answers are written first.
- B and C build 40,000 tokens of context in three steps, pause, then ask a question. B turns on `warming`; C sets `cache.ttl` to `1h`. The other arm changes nothing.

## A win

- **A:** no fewer correct answers, median cost per task at least 10% lower, and a new command used in half of the runs where one fits. Otherwise no saving is claimed.
- **B, C:** in all three repeats the first request after the pause reads at least 90% of the earlier prefix from cache, and total cost is lower.

A win in B or C makes the setting a recommendation, and a default only if `bin/branch metrics --tools` shows enough pauses:

- 30 minutes of keep-warm costs up to 7 pings: 29% of one rewrite. It pays if you return in time after at least 3 of 10 long pauses.
- The one-hour cache makes every write 60% dearer. It pays if pauses of 5 to 60 minutes rewrite at least 63% as many tokens as are otherwise written.

## Stop rules

Stop at $20 in total. End a run at $1.50 or 40 steps. Report unfinished runs.

## Needed from you

Approval of this plan and limit, and an `api.anthropic.com` key.
