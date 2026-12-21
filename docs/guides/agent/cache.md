# Cache reuse and cost

## Read the report

`bin/branch metrics --sessions` groups `steps.jsonl` by session, highest `api_est` first. Only `warm` steps should have hit.

| Class | Meaning |
|---|---|
| `cold` | first step of a session |
| `reset` | after a finished compaction, or a model change |
| `idle` | at least 30 minutes (Claude: 5, or the configured cache lifetime) since the previous step ended |
| `warm` | none of these; restarts stay warm |
| `unknown` | missing or zero counters |

A spike is a warm step that sent at least 20,000 uncached tokens and read under half its context. Three in a row raise `write_storm=`, one plugin warning and one row in `target/agent-metrics/alerts.jsonl`; the prompt never mentions it. A spike means the prefix changed or the provider dropped it. The counters cannot tell which.

`api_est` uses published API rates, including cache writes and long-context tiers. `billing=unverified`: rows do not show plan logins. Subscription providers show `n/a`; `+` marks unpriced steps.

`.opencode/compact/storm-reconstruction.fixture.jsonl` is rebuilt from reported totals, not recorded.

`bin/branch metrics --tools` shows, per tool: calls, bytes, failures, exact repeats and the price of carrying each result through later steps. It adds reads already visible, idle gaps that lost the cache, and a simulation of 150k, 200k and 250k ceilings. It prints totals only, at API rates even for plan logins; `unknown` means not recorded.

## Optional: longer cache life

Both settings are off; [no paid test](paid-test.md) has shown a gain. Put them in `.opencode/opencode.jsonc`.

- `"warming": { "duration": "30 minutes" }`: the host pings an idle top-level session before its cache expires. The plugin shapes pings like normal turns, so they match the cached prefix. Each ping costs one cached read.
- `"providers": { "anthropic": { "settings": { "cache": { "ttl": "1h" } } } }`: Claude keeps the cache for an hour, but every write costs 2x input instead of 1.25x. It covers the whole provider and is ignored inside a variant; for one agent, define a model alias. Not tested with the `claude-agent` login. Reports then use the one-hour price and idle limit.

[Results and what did not help](request-cost.md)
