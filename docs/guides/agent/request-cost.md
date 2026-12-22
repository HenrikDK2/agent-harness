# Request cost

## Results: `5e0ebef` → current

| Measured | Before | After |
|---|---|---|
| Six navigation questions, replayed | 13 steps, 19.2 kB | 6 steps, 17.9 kB |
| 31 chosen slips, useful first answer | 3 (3 false `absent`) | 30 |
| 111 `read` calls from 60 trial agents, failed | 8 | 0 |
| Tool text per request, bytes: lead | 8,421 | 7,740 |
| runner, workers | 8,396 | 5,374 |
| reviewer / scout | 6,281 / 5,948 | 3,259 / 3,514 |

**Bounded commands run instead of being refused.** Blind trial, 6 tasks, 18 Haiku runs per arm, emulated outside OpenCode ([prices](../../../tests/trial_cost.py)): median cost −21% (0.96¢ → 0.76¢), mean steps 8.6 → 6.1 (p < 0.001), refused runs 14 → 2, all correct.

**Shell edits run instead of being refused**, if the role may edit that file. A refusal made agents write the same code twice. Three hard edits with hidden checks, 6 Sonnet runs per arm: 20.9¢ → 15.3¢ (−27%, p = 0.009), all correct.

**Search results name the enclosing function.** Two tasks, 16 blind Haiku runs per arm, all correct: "who calls this" cost 0.78¢ → 0.56¢ (median, p = 0.008). Sonnet, 4 runs per arm: 6.87¢ → 5.94¢ (p = 0.11). Finding code from a description: no change.

**Separate reads** instead of `;`: cut calls 1.17 → 0.33 per task (36 runs, p < 0.001).

**`around` in one call:** later reads 2.9 → 1.4 per run (24 runs, p = 0.001), similar cost.

## What the plugin changes

- **Compaction at 200k** (Haiku 90k). The host's silent preparation near 190k no longer blocks it.
- **Short tool descriptions** for Astra and Claude, when the host's text matches a known hash.
- **MCP list and read tools** leave subagents if the config names no MCP server, even a disabled one. OpenCode's own two skills leave if the project adds none.
- **`git ls-files`** is grouped by folder with every name kept, up to 2,000 bytes.
- **Search hits** (up to 30) in code end with `src/a.py: 12 in Store.load`.
- **Cut results** name up to 8 odd hidden lines, or failures after a failed command. Diffs up to 16,000 bytes come whole.
- **Broken edits**, also through the shell, in Python, shell, JavaScript or TypeScript add `new syntax error: PATH:LINE MESSAGE`. Project code never runs.

[Tried without gain](tried.md) · [Longer cache life](cache.md#optional-longer-cache-life)
