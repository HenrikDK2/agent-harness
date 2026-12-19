# Token and quality rules

Save tokens and cut review rounds via grouping, post-grouping routing, early design checks, masking, and deterministic verification.

## 1. Three-band cascade routing
Group and sequence work via [planning](planning.md) first, then pick role and `band` (`1`/`2`/`3`):
- **Band 1 (`runner`, `scout`, Band 1 `reviewer`):** mechanical low-risk fixes (bounds/terminators/`EINTR`), batched routine docs/config edits, post-ACCEPT rebases, clean merges, gate reruns, lookups, docs-only reviews.
- **Band 2 (`worker`, Band 2 `scout`/`reviewer`):** standard bugs, perf, scoped validation security fixes (with Band 3 `reviewer`), claim-disproof research, small/delta re-reviews.
- **Band 3 (`lead`, Band 3 `worker`/`reviewer`):** complex security boundaries (`unsafe`/auth/lock/firewall/privilege), concurrency/crafted-input/flaky-timing, security reviews, takeovers (after two Band 3 rejects, rethink with Band 2 `scout`).

## 2. Design gate & JSON ledger
For Band 3, `#xhigh`, or multi-module/stateful branches, record a <=15-line contract via `bin/branch contract`. Code only after approval (or with an embedded pre-approved contract). Track state, optional deps, and exclusive resources in `bin/branch`.

## 3. Cache, masking & telemetry
- Keep static prompts first; never inject dates or hashes into system prompts.
- `.opencode/compact/` masks bulky old outputs in 5-turn cache-safe chunks (full path emitted once), breaks 3x/5x failing loops and unchanged reads, routes subagents by Band with quota failover (`routes.jsonl`), compacts at 90k (Haiku) / 200k, and logs `bin/branch metrics`.

## 4. Cheap verifiers & batch hygiene
- Pass `<project-gate>` and mutation checks before `reviewer`; full suites run in CI.
- Reuse one warm build (`sccache`/reflink `target/`) across worktrees. Verify the base gate once per batch, list env skips in briefs, and apply the Rule of Two ([rejects](../checklists/rejects.md)).
