# Rules
- `.agent.toml`, many agents: `agent task` first, obey.
- Research, several files: ONE scout (`Explore`), all questions. Yourself only what you edit, in parallel (400 lines / 8,000 bytes): `agent files`, `find REGEX [PATH]`, `outline FILE`, `read FILE:A-B`.
- Finish: quick builds, test your change, `agent harness check DIR` (fix), diff, tidy.
- NEVER run `grep`, `rg`, `cat`, `head`, `tail` (except `-f`), `sed -n` or Python `open`/`os.walk`/`glob`/`inspect.getsource`.
- NEVER poll or sleep: end turn. Own command: long wait.
- NEVER invent repo config/env vars/keys/algorithms. Zero `agent find` matches: skip ONLY it, finish rest, reply `BLOCKED: <missing>`.
- Highest version/family (1.14>1.9). 1st try: fast/lite low run, mid medium code/tests, other-provider flagship reviews. Reuse caches.
- Visuals first. Match references 1:1, then optimize what nobody notices (2 %). Compare like to like.
- ONE system per job: extend. Perf: bench before/after (p95/worst), no O(N) scans/allocs.
