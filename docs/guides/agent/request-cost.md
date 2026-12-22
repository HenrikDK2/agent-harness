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

**The guard runs bounded commands instead of refusing them.** Blind trial, 6 tasks, 18 Haiku runs per arm, emulated outside OpenCode ([prices](../../../tests/trial_cost.py)): median cost −21% (0.96¢ → 0.76¢), mean steps 8.6 → 6.1 (p < 0.001), runs with a refusal 14 → 2, all answers correct. Not tested on Sonnet or Opus.

**Search results name the enclosing function.** Two tasks, 16 blind Haiku runs per arm, all correct: "who calls this" cost 0.78¢ → 0.56¢ (median, p = 0.008). Finding code from a description: no change.

**Earlier trials: no proven saving.** [Test A](paid-test.md): median cost 0% on Sonnet, +6% on Haiku.

**Separate reads** instead of `;`: cut calls fell from 1.17 to 0.33 per task (36 runs, p < 0.001).

**`around` in one call:** later reads fell from 2.9 to 1.4 per run (24 runs, p = 0.001). Cost fell 1–4%: within noise.

**Slower.** `find` in 2,000 files: 14 → 28 ms, because it sorts.

## What the plugin changes

- **Compaction at 200k** (Haiku 90k). The host's silent preparation near 190k no longer blocks it.
- **Short tool descriptions** for Astra and Claude, when the host's text matches a known hash.
- **MCP list and read tools** leave subagents if the config names no MCP server, even a disabled one.
- **`git ls-files`** is grouped by folder with every name kept, up to 2,000 bytes.
- **Search hits** (up to 30) in code files end with `src/a.py: 12 in Store.load`, if each line matches the file.
- **Cut results** name up to 8 hidden lines that differ from the rest, or failures after a failed command.
- **Broken edits** in Python, shell, JavaScript or TypeScript add `new syntax error: PATH:LINE MESSAGE`. Project code never runs.

[Tried without gain](tried.md) · [Longer cache life](cache.md#optional-longer-cache-life)
