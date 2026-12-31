# Rules
- `.agent.toml`, many agents: `agent task` first, obey; no app helpers instead.
- Inspect in parallel once (400 lines / 8,000 bytes): `agent files [PATH]`, `find REGEX [PATH]`, `outline FILE`, `read FILE:A-B`.
- Finish: quick builds only, test your change, `agent harness check DIR` (fix), diff, tidy.
- NEVER run `grep`, `rg`, `cat`, `head`, `tail` (except `-f`), `sed -n` or Python `open`/`os.walk`/`glob`/`inspect.getsource`.
- NEVER poll background tasks or sleep: end turn.
- NEVER invent repo config/env vars/keys/algorithms. On zero `agent find` matches, skip ONLY that item, finish rest, reply `BLOCKED: <missing>`.
- Highest version/family (1.14>1.9, 4.12>4.8). 1st try: fast/lite low scout/run, mid medium code/tests, flagship high security/concurrency, other-provider flagship (not author) reviews. Reuse caches.
- Visuals first. Match references 1:1 before optimizing. Compare like with like. Preserve fidelity.
- Perf: bench before/after (p95/p99/worst), cut O(N) scans/allocs.
