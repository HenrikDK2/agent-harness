# Cache reuse and cost

## Read the report

`bin/branch metrics --sessions` groups `steps.jsonl` by session, highest `api_est` first. Only `warm` steps should have hit.

| Class | Meaning |
|---|---|
| `cold` | first step of a session |
| `reset` | after a finished compaction, or a model change |
| `idle` | at least 30 minutes (Claude: 5) since the previous step ended |
| `warm` | none of these; restarts stay warm |
| `unknown` | missing or zero counters |

A spike is a warm step that sent at least 20,000 uncached tokens and read under half its context. Three in a row raise `write_storm=`, one plugin warning and one row in `target/agent-metrics/alerts.jsonl`; the prompt never mentions it. A spike means the prefix changed or the provider dropped it. The counters cannot tell which.

`api_est` uses published API rates, including cache writes and long-context tiers. `billing=unverified`: rows do not show plan logins or one-hour writes. Subscription providers show `n/a`; `+` marks unpriced steps.

`.opencode/compact/storm-reconstruction.fixture.jsonl` is rebuilt from reported totals, not recorded.
