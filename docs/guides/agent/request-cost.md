# Request cost

## Compaction ceiling

The plugin asks for compaction at 200k tokens (Claude Haiku 90k). On models with about 272k of input the host prepares a summary earlier, near 190k, without an event. The plugin now ignores that preparation, so its request fires on time and reuses the prepared summary. Before, the session grew to the host's own limit.

## Text per request

Astra and Claude get the same reviewed short tool descriptions when the host's text matches a known hash. Subagents lose the MCP list and read tools if the session starts with no MCP server in the config, even a disabled one; the choice then stays fixed. `git ls-files` output is grouped by folder with every name kept, up to 2,000 bytes; longer lists keep the recoverable excerpt.

## Broken edits

After `edit`, `write` or `patch`, the plugin parses Python, shell and JavaScript/TypeScript files. A file that parsed before and no longer does adds one line to that result: `new syntax error: PATH:LINE MESSAGE`. It never runs project code, stops after two seconds, and otherwise adds nothing.

## Optional: longer cache life

Both settings are off. No paid test has shown a gain yet. `bin/branch metrics --tools` shows what idle gaps cost you. Put them in `.opencode/opencode.jsonc`.

- `"warming": { "duration": "30 minutes" }`: the host pings an idle top-level session shortly before its cache expires. The plugin shapes pings like normal turns, so they match the cached prefix. Each ping is billed as one cached read.
- `"providers": { "anthropic": { "settings": { "cache": { "ttl": "1h" } } } }`: Claude keeps the cache for an hour, but every write costs 2x input instead of 1.25x. It applies to the whole provider and is ignored inside a variant. For one agent, define a model alias with this setting. Not tested with the `claude-agent` login. Reports then use the one-hour price and idle limit.

## Tried without gain

- Clipped shell output needed no new check: its text already marks it partial.
