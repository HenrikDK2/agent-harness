# Request cost

## Results: `5e0ebef` → current

| Measured | Before | After |
|---|---|---|
| Six navigation questions, replayed | 13 steps, 19.2 kB | 6 steps, 17.9 kB |
| 31 chosen slips, useful first answer | 3 (3 false `absent`) | 30 |
| Tool text per request, bytes: lead | 8,421 | 7,740 |
| runner, workers | 8,396 | 5,741 |
| reviewer / scout | 6,281 / 5,948 | 3,626 / 3,881 |

System text grew 41–74 bytes per role.

**Blind trial.** Twelve Haiku agents, five on the old version, each answered ten questions. Steps were equal (8.5), because models batch calls, so replayed steps overstate the gain. New text fell 13%. Estimated cost fell 3%, within noise: **no proven saving**. One old-version agent called an existing function absent, because `find` skipped hidden folders.

**Slower.** `find` in a tree of 2,000 files: 14 → 28 ms. Sorting makes equal calls return equal text and names every matching file; a repeated search costs far more. No other command lost over 5% and 2 ms.

## What the plugin changes

- **Compaction at 200k** (Haiku 90k). On models with about 272k of input the host prepares a summary near 190k without an event. The plugin ignores that preparation, so its request fires on time and reuses the summary.
- **Short tool descriptions** for Astra and Claude, when the host's text matches a known hash.
- **MCP list and read tools** leave subagents if a session starts with no MCP server in the config, even a disabled one.
- **`git ls-files`** is grouped by folder with every name kept, up to 2,000 bytes; longer lists keep the recoverable excerpt.
- **Broken edits.** After `edit`, `write` or `patch` a Python, shell, JavaScript or TypeScript file that stopped parsing adds `new syntax error: PATH:LINE MESSAGE`. It never runs project code.

## Tried without gain

- Listing `-F` in the help: models added it to regexes (13 of 197 calls; 0 of 76 once removed).
- Clipped shell output already marks itself partial; no check needed.
- Shortening `edit` was estimated, not built: 150 tokens save $0.001 per worker, less than one failed edit costs.
- Outside studies, not repeated here: compressing or pruning old results raised total cost.

[Longer cache life](cache.md#optional-longer-cache-life) · [Paid test plan](paid-test.md)
