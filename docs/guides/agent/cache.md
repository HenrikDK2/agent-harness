# Cache reuse and cost

## Read the report

`bin/branch metrics --sessions` groups `steps.jsonl` by session, highest `api_est` first. Hit rate is reads / (ordinary input + reads + writes). Only `warm` steps should have hit.

| Class | Meaning |
|---|---|
| `cold` | first step of a session |
| `reset` | after a finished compaction, or a model change |
| `idle` | at least 30 minutes (Claude: 5, or the configured cache lifetime) since the previous step ended |
| `warm` | none of these; restarts stay warm |
| `unknown` | missing or zero counters |

A spike is a warm step that sent at least 20,000 uncached tokens and read under half its context. The prefix changed or the provider dropped it; the counters cannot tell which. Three in a row raise `write_storm=`, one plugin warning and one row in `target/agent-metrics/alerts.jsonl`. The prompt never mentions it.

`api_est` uses published API rates, including cache writes and long-context tiers. `billing=unverified`: rows do not show plan logins. Subscription providers show `n/a`; `+` marks unpriced steps.

`bin/branch metrics --tools` shows, per tool, calls, bytes, failures, exact repeats and the price of carrying each result through later steps. It adds the share of lookups in files that went through `bin/agent` (asked by the agent or rewritten by the [shell guard](limits.md)) and that were refused, reads already visible, idle gaps that lost the cache, and a simulation of other compaction ceilings. Totals only; `unknown` means not recorded.

## Optional: longer cache life

Off by default. Turn one on only if the report shows many `idle` steps. Both go in `.opencode/opencode.jsonc`.

- `"providers": { "anthropic": { "settings": { "cache": { "warming": { "duration": "20 minutes" } } } } }`: the host pings a top-level session every 4 minutes, also while it waits for a subagent. Pings after the last answer are wasted.
- `"providers": { "anthropic": { "settings": { "cache": { "ttl": "1h" } } } }`: Claude keeps the cache for an hour, but every write costs 2x input instead of 1.25x. It covers the whole provider and is ignored inside a variant; for one agent, define a model alias. Untested with the `claude-agent` login. Reports then use the one-hour price and idle limit.
