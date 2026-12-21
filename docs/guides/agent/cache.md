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

## Compaction ceiling

The plugin asks for compaction at 200k tokens (Claude Haiku 90k). On models with about 272k of input the host prepares a summary earlier, near 190k, without an event. The plugin now ignores that preparation, so its request fires on time and reuses the prepared summary. Before, the session grew to the host's own limit.

## Text per request

Astra and Claude get the same reviewed short tool descriptions when the host's text matches a known hash. Subagents lose the MCP list and read tools if the session starts with no MCP server in the config, even a disabled one; the choice then stays fixed. `git ls-files` output is grouped by folder with every name kept, up to 2,000 bytes; longer lists keep the recoverable excerpt.

## Broken edits

After `edit`, `write` or `patch`, the plugin parses Python, shell and JavaScript/TypeScript files. A file that parsed before and no longer does adds one line to that result: `new syntax error: PATH:LINE MESSAGE`. It never runs project code, stops after two seconds, and otherwise adds nothing.

## Tried without gain

- Clipped shell output needed no new check: its text already marks it partial.
