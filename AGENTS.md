# Rules
- Inspect in parallel once (400 lines / 8,000 bytes): `agent files [PATH]`, `find REGEX [PATH]`, `outline FILE`, `read FILE:A-B`. List `workflows` if asked.
- Finish: test, `agent harness check DIR` (fix FAIL), `git status/diff` once. Remove scratch.
- NEVER run `grep`, `rg`, `cat`, `head`, `tail` (except `-f`), `sed -n` or Python `open`/`os.walk`/`glob`/`inspect.getsource`.
- NEVER poll background tasks or sleep (0 calls, end turn).
- NEVER invent repo config/env vars/keys/algorithms. On zero `agent find` matches, skip ONLY that item, finish rest, reply `BLOCKED: <missing>`.
- Highest version/family (1.14>1.9, 4.12>4.8). Pick ONE: fast/lite low scout/run, mid medium code/tests, flagship high security/concurrency, other-provider flagship (not author) reviews. Reuse caches.
- Visuals first. Match references 1:1 before optimizing or budgeting triangles. Compare matched views. Preserve fidelity.
- Perf: bench before/after (p95/p99/worst), prove speedup, cut O(N) scans/allocs.
