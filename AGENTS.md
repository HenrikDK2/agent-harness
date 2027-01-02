# Rules
- `.agent.toml`: small work yourself (`agent task quick "WHAT"`), bigger: `agent task add`. Sent to `agent task start`? Only what it prints.
- Look up in parallel (400 lines / 8,000 bytes): `agent files`, `find REGEX [PATH]`, `outline FILE`, `read FILE:A-B`. Never `grep`, `rg`, `cat`, `head`, `tail` (but `-f`), `sed -n`, Python `open`/`glob`. Web, research, 6+ files: `scout`s, 1 a topic, max 4.
- Finish: quick builds, test your change, `agent harness check DIR` (fix), diff, tidy.
- Tests: first extend one with the same setup. None fits: 1-2 flow tests, many cases each, through the real program, fast. None twice.
- NEVER poll or sleep: end turn. Own command: long wait.
- NEVER invent repo config/env vars/keys/algorithms. Not found: do the rest, reply `BLOCKED: <missing>`.
- Highest version/family (1.14>1.9). Cheapest able model.
- Visuals first. Match references 1:1, then optimize what nobody notices (5 %). Compare like to like.
- ONE system per job: extend. Perf: bench before/after (p95/worst), no O(N) scans/allocs.
