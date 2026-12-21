# Request cost

## Compaction ceiling

The plugin asks for compaction at 200k tokens (Claude Haiku 90k). On models with about 272k of input the host prepares a summary earlier, near 190k, without an event. The plugin now ignores that preparation, so its request fires on time and reuses the prepared summary. Before, the session grew to the host's own limit.

## Text per request

Astra and Claude get the same reviewed short tool descriptions when the host's text matches a known hash. Subagents lose the MCP list and read tools if the session starts with no MCP server in the config, even a disabled one; the choice then stays fixed. `git ls-files` output is grouped by folder with every name kept, up to 2,000 bytes; longer lists keep the recoverable excerpt.

## Broken edits

After `edit`, `write` or `patch`, the plugin parses Python, shell and JavaScript/TypeScript files. A file that parsed before and no longer does adds one line to that result: `new syntax error: PATH:LINE MESSAGE`. It never runs project code, stops after two seconds, and otherwise adds nothing.

## Tried without gain

- Clipped shell output needed no new check: its text already marks it partial.
