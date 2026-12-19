# Token and quality rules

Save tokens and cut review rounds via grouping, post-grouping routing, early design checks, masking, and deterministic verification.

## 1. Three-band cascade routing
Group and sequence work via [planning](planning.md) first, then pick role and `band` (`1`/`2`/`3`):
- **Band 1 (`runner`, `scout`, Band 1 `reviewer`):** mechanical low-risk fixes (bounds/terminators/`EINTR`), batched routine docs/config edits, post-ACCEPT rebases, clean merges, gate reruns, lookups, docs-only reviews.
- **Band 2 (`worker`, Band 2 `scout`/`reviewer`):** **default for code.** Bounded, clear-spec changes (single fixes or large multi-item batches): bug fixes, small features, flags/options, localized refactors, perf tuning, scoped validation (with Band 3 `reviewer`), claim-disproof research, small/delta re-reviews.
- **Band 3 (`lead`, `worker-big`, Band 3 `reviewer`):** pick `worker-big` **only** on triggers: multi-module/state-machine or interface redesign, ambiguous root cause/tradeoffs, complex security (`unsafe`/auth/lock/firewall/privilege), concurrency/crafted-input/flaky-timing, read-only [pre-optimization SOTA research & architecture audit](../checklists/performance.md) (distinct from Band 1/2 `scout`), or takeover (wider scope, heavy findings, 2nd `REJECT`). After two `worker-big` rejects, rethink with Band 2 `scout`.

## 2. Design gate & JSON ledger
For `worker-big`, Band 3, `#xhigh`, or multi-module/stateful branches, record a <=15-line contract via `bin/branch contract`. Code only after approval (or embedded contract). Track state, deps, and exclusive resources in `bin/branch`.

## 3. Cache, masking & telemetry
- Keep static prompts first; never inject dates or hashes into system prompts.
- `.opencode/compact/` masks bulky old outputs in 5-turn cache-safe chunks (full path emitted once), breaks 3x/5x failing loops and unchanged reads, routes subagents by Band with quota failover (`routes.jsonl`), compacts at 90k (Haiku) / 200k, and logs `bin/branch metrics`.

## 4. Cheap verifiers & batch hygiene
- Workers stick to quick non-compiled checks (<10 s) and skip heavy builds, `<project-gate>`, and mutation checks (unless optimizing test/build speed on a warm build); `reviewer` audits diffs in parallel while workers start the next independent phase.
- Batch ready `ACCEPT`ed groups into one warm-build `runner` (`target/`/`sccache`) for `<project-gate>` and compiled tests instead of compiling per group; full suites run in CI. Verify base gate once/batch, list env skips in briefs, and apply the Rule of Two ([rejects](../checklists/rejects.md)).
