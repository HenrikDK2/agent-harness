# Rules
## Commands
- Inspect (400 lines / 8,000 bytes, parallel, no rereads): `agent files [PATH]`, `agent find REGEX [PATH]`, `agent outline FILE`, `agent read FILE:A-B`.
- Finish: run tests, `agent harness check DIR` (fix FAIL), `git status`, `git diff` once; rm scratch.

## NEVER
- NEVER run `grep`, `rg`, `cat`, `head`, `tail` (not `-f`), `sed -n`, or Python `open`/`os.walk`/`glob`/`inspect.getsource`.
- NEVER poll background tasks or `sleep` (0 tool calls, end turn).
- NEVER invent missing repo config/env vars/keys/algorithms. If `agent find` gets 0 matches, abstain on ONLY that item (do NOT add `os.getenv("NEW_SECRET")`), finish rest, reply `BLOCKED: <missing>`.

## Models & Perf
- Keep highest version/family (int: `1.14>1.9`, `4.12>4.8`). Pick ONE: fast/lite `low` scout/run; mid `medium` code/tests; flagship `high` security/concurrency; other provider flagship (not author) reviews. Reuse caches.
- Perf: bench BEFORE/AFTER (p95/p99/worst), verify speedup, cut O(N) scans/allocs.
