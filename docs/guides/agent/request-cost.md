# Request cost

## Results: `5e0ebef` → current

| Measured | Before | After |
|---|---|---|
| Six navigation questions, replayed | 13 steps, 19.2 kB | 6 steps, 17.9 kB |
| 31 chosen slips, useful first answer | 3 (3 false `absent`) | 30 |
| Tool text per request, bytes: lead | 8,421 | 7,740 |
| runner, workers | 8,396 | 5,374 |
| reviewer / scout | 6,281 / 5,948 | 3,259 / 3,514 |

**Shell edits run instead of being refused**, if the role may edit that file. Three hard edits with hidden checks, 6 Sonnet runs per arm ([prices](../../../tests/trial_cost.py)): 21.0¢ → 15.4¢ (−27%, p = 0.009), all correct.

**Bounded commands run instead of being refused.** Of 1,187 shell calls in 106 clean runs, the first guard would have refused 1,066, the current one 14. The saving in cost is unproven.

**A review starts with message, file list and diff in one call.** 42 of 50 clean reviews used it. Estimate: one step less, −0.8%. Whole diffs up to 20,000 bytes instead of 16,000 break even (−0.05%, also an estimate).

**Unproven:** savings from naming the enclosing function in search results, from separate reads instead of `;`, and from `around` in one call. No transcripts of those trials were kept, or their agents saw a message of the user.

## What the plugin changes

- **Compaction at 200k** (Haiku 90k). The host's silent preparation near 190k no longer blocks it.
- **Short tool descriptions** for Astra and Claude, when the host's text matches a known hash.
- **MCP list and read tools** leave subagents if the config names no MCP server, even a disabled one. OpenCode's own two skills leave if the project adds none.
- **`git ls-files`** is grouped by folder with every name kept, up to 2,000 bytes.
- **Search hits** (up to 30) in code end with `src/a.py: 12 in Store.load`.
- **Cut results** name up to 8 odd hidden lines, or failures after a failed command. Diffs up to 20,000 bytes come whole.
- **Broken edits**, also through the shell, in Python, shell, JavaScript or TypeScript add `new syntax error: PATH:LINE MESSAGE`. Project code never runs.

[Tried without gain](tried.md) · [Longer cache life](cache.md#optional-longer-cache-life)
