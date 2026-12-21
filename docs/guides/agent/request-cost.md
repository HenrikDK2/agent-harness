# Request cost

## Results: `5e0ebef` → current

| Measured | Before | After |
|---|---|---|
| Six navigation questions, replayed | 13 steps, 19.2 kB | 6 steps, 17.9 kB |
| 31 chosen slips, useful first answer | 3 (3 false `absent`) | 30 |
| 111 `read` calls from 60 trial agents, failed | 8 | 0 |
| Tool text per request, bytes: lead | 8,421 | 7,740 |
| runner, workers | 8,396 | 5,741 |
| reviewer / scout | 6,281 / 5,948 | 3,626 / 3,881 |

System text grew by at most 162 bytes per role.

**Blind trials: no proven saving.** Agents batch calls, so replays overstate it. [Test A](paid-test.md), 48 agents: median cost 0% on Sonnet, +6% on Haiku.

**Separate reads.** Sonnet joined reads with `;`, so 25% of its calls passed the host's 8,000-byte cut. `shared-shell.md` now asks for separate calls in one turn. In 36 runs, all correct, cut calls fell from 1.17 to 0.33 per task (p < 0.001). Estimated cost fell 1.3–4%: within noise.

**`around` settles the question.** It now searches every indexed file as text and says so. Agents who then searched for the name again: 15 of 16 before, 3 of 6 after. Estimated cost fell 2.6% over 16 correct runs: within noise.

**Slower.** `find` in a tree of 2,000 files: 14 → 28 ms. It sorts, so equal calls match. No other command lost over 5% and 2 ms.

## What the plugin changes

- **Compaction at 200k** (Haiku 90k). The plugin ignores the host's silent summary preparation near 190k, so its own request fires on time.
- **Short tool descriptions** for Astra and Claude, when the host's text matches a known hash.
- **MCP list and read tools** leave subagents if the config names no MCP server, even a disabled one.
- **`git ls-files`** is grouped by folder with every name kept, up to 2,000 bytes.
- **Broken edits.** A Python, shell, JavaScript or TypeScript edit that stops a file parsing adds `new syntax error: PATH:LINE MESSAGE`. Project code never runs.

## Tried without gain

- A larger `read` limit: the host cuts at 8,000 bytes.
- Listing `-F` in the help: models added it to regexes.
- Shortening `edit`: saves $0.001 per worker, less than one failed edit costs.
- Pruning old results: raised total cost in outside studies.

[Longer cache life](cache.md#optional-longer-cache-life)
