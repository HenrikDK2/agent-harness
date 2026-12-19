# Token and quality rules

Cut tokens and review rounds via grouping, post-grouping routing, design gates, masking, and deterministic checks.

## 1. Three-band cascade routing
Group and sequence via [planning](planning.md) first, then pick role and `band` (`1`/`2`/`3`):
- **Band 1 (`runner`, `scout`, Band 1 `reviewer`):** mechanical fixes (bounds/terminators/`EINTR`), batched docs/config edits, post-ACCEPT rebases, clean merges, gate reruns, lookups, docs-only reviews.
- **Band 2 (`worker`, Band 2 `scout`/`reviewer`):** **default for code.** Bounded, clear-spec fixes or large multi-item batches (bugs, small features, flags/options, localized refactors, perf tuning, scoped validation with Band 3 `reviewer`), claim-disproof research, small/delta re-reviews.
- **Band 3 (`lead`, `worker-big`, Band 3 `reviewer`):** `worker-big` **only** on triggers: multi-module/state-machine/interface redesign, ambiguous root cause/tradeoffs, complex security (memory-safety/auth/lock/firewall/privilege), concurrency/crafted-input/flaky-timing, read-only [SOTA audit](../checklists/sota-audit.md) (`#xhigh` by default; distinct from Band 1/2 `scout`), or takeover (wider scope, heavy findings, 2nd `REJECT`). After two `worker-big` rejects, rethink with Band 2 `scout`.

## 2. Design gate & JSON ledger
For `worker-big`, Band 3, `#xhigh`, or multi-module/stateful branches, record a <=15-line `bin/branch contract`; code only after approval (or embedded contract). Track state, deps, and exclusive resources in `bin/branch`.

## 3. Cache, masking & telemetry
- Keep static prompts first; never inject dates/hashes into system prompts.
- `.opencode/compact/` masks bulky outputs in 5-turn cache-safe chunks (path emitted once), breaks 3x/5x failing loops and unchanged reads, routes by Band with quota failover (`routes.jsonl`), compacts at 90k (Haiku) / 200k, and logs `bin/branch metrics`.

## 4. Cheap verifiers & batch hygiene
- Workers run non-compiled checks (<10 s) and skip heavy builds, `<project-gate>`, and mutation checks (except warm-build speed tuning); `reviewer` audits diffs in parallel while workers start the next independent phase.
- Batch `ACCEPT`ed groups into one warm-build `runner` (shared cache) for `<project-gate>` and compiled tests; full suites run in CI. Verify base gate once/batch, list env skips in briefs, and apply the Rule of Two ([rejects](../checklists/rejects.md)).
