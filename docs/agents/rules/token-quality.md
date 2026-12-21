# Token and quality rules

Cut tokens/rounds via grouping, post-grouping routing, design gates, masking, and deterministic checks.

## 1. Three-band cascade routing
Group via [planning](planning.md) first, then pick role + `band` (`1`/`2-lite`/`2`/`3`). **Own provider only** (never cross-provider unless user specifies):
- **Band 1 (`runner`, `scout`, Band 1 `reviewer`):** mechanical/verifiable work (escalate on failure, not file count). Effort: `#low` (lookups, greps, branch/ancestry/stale-ref inventory), `#medium` (tests/builds/gates, logs, fmt/spelling, simple docs, clean rebases/merges), `#high` (multi-file docs/config, stale-ref sweeps, docs/fmt/lint/spelling-only reviews, bounds/terminators/`EINTR`, clean splits/imports/migrations; no semantic logic).
- **Band 2 (`worker`, `reviewer`, Band 2 `scout`):** **default for code/reviews** (complex features, unclear-cause bugs, facades, refactors, perf tuning, claim-disproof, standard/delta/API [ref](../checklists/reference-parity.md) reviews). **`2-lite`** (no lite model → Band 2 `#medium`): multi-file mechanical refactors (splits, renames, imports, bulk lint/clippy/type fixes), small/clear bug fixes, simple features, config/CLI/UI tweaks, error propagation, pattern tests/fixtures, glue, clean conflicts, doc migrations w/ link checks, mechanical/refactor/doc reviews. **Match reviewer `band` to diff class; batch trivial/lint/doc reviews into 1 reviewer/wave.**
- **Band 3 (`lead`, `worker-big`, Band 3 `reviewer`):** **closed allowlist:** `ambiguous` (open-ended), `sprawling` (coupled semantic logic, not file count), `security` (memory-safety/auth/lock/privilege/data-loss/persistence), `concurrency` (races/crafted-input/flaky-timing), `sota-audit` (`#xhigh`, [SOTA](../checklists/sota-audit.md)), `perceptual-ref` (visual/UI/audio/motion), `takeover` (reviewer-flagged capability/design limit—not reject count), or `escalate-band`. **No tag → Band 2** (ordinary 2nd `REJECT`: sharper brief, fresh Band 2 worker, or `scout`). Never reuse `worker-big` for merges, fmt/lint, or mechanical follow-ups (use `runner`/`2-lite`/`worker`). Cost control never blocks a matching tag. After 2 `worker-big` rejects → Band 2 `scout`.

## 2. Design gate & JSON ledger
`worker-big`, Band 3, `#xhigh`, or multi-module/stateful branches: ≤15-line `bin/branch contract`; code only after approval (or embedded contract). Track state, deps, exclusive resources in `bin/branch`.

## 3. Cache, masking & telemetry
- Static prompts first; no dates/hashes in system prompts.
- `.opencode/compact/` masks bulky outputs (5-turn cache-safe chunks, path emitted once), breaks 3x/5x loops & dup reads, Band-routes w/ quota failover (`routes.jsonl`), compacts at 90k (Haiku)/200k, logs `bin/branch metrics`.

## 4. Cheap verifiers & batch hygiene
- Workers run non-compiling checks (<10s), skip heavy builds/`<project-gate>`/mutation checks (except warm-build tuning); `reviewer` audits diffs in parallel while workers start next independent phase.
- Batch `ACCEPT`ed groups in one warm `runner` (shared cache) for `<project-gate>` + compiled tests; full suites in CI. Verify base gate once/batch (record known baseline failures by rule/file/summary; block only new/regressed failures during fixes; full gate still required before landing), list env skips, apply Rule of Two ([rejects](../checklists/rejects.md)).
