# Token and quality rules

Cut tokens/rounds via grouping, post-grouping routing, design gates, masking, and deterministic checks.

## 1. Three-band cascade routing
Group via [planning](planning.md) first, then pick role + `band` (`1`/`2`/`3`). **Own provider only** (never cross-provider unless user specifies):
- **Band 1 (`runner`, `scout`, Band 1 `reviewer`):** mechanical fixes (bounds/terminators/`EINTR`), batched docs/config, post-ACCEPT rebases, clean merges, gate reruns, lookups, docs-only reviews.
- **Band 2 (`worker`, `reviewer`, Band 2 `scout`):** **default for code/reviews** (clear guidelines, cohesive scope: fixes, multi-file features, wiring, facades, batches, refactors, perf tuning, claim-disproof, standard/delta reviews, deterministic text/code/API [ref](../checklists/reference-parity.md) reviews; escalate on ambiguity).
- **Band 3 (`lead`, `worker-big`, Band 3 `reviewer`):** **content-gated:** ambiguous/open-ended or sprawling/coupled scope, complex security (memory-safety/auth/lock/firewall/privilege), concurrency/crafted-input/flaky-timing, [SOTA audit](../checklists/sota-audit.md) (`#xhigh`), perceptual [ref](../checklists/reference-parity.md) (visual/UI/audio/motion), takeover (2nd `REJECT`/heavy findings), or `ESCALATE BAND`. After 2 `worker-big` rejects → Band 2 `scout`.

## 2. Design gate & JSON ledger
`worker-big`, Band 3, `#xhigh`, or multi-module/stateful branches: ≤15-line `bin/branch contract`; code only after approval (or embedded contract). Track state, deps, exclusive resources in `bin/branch`.

## 3. Cache, masking & telemetry
- Static prompts first; no dates/hashes in system prompts.
- `.opencode/compact/` masks bulky outputs (5-turn cache-safe chunks, path emitted once), breaks 3x/5x loops & dup reads, Band-routes w/ quota failover (`routes.jsonl`), compacts at 90k (Haiku)/200k, logs `bin/branch metrics`.

## 4. Cheap verifiers & batch hygiene
- Workers run non-compiling checks (<10s), skip heavy builds/`<project-gate>`/mutation checks (except warm-build tuning); `reviewer` audits diffs in parallel while workers start next independent phase.
- Batch `ACCEPT`ed groups in one warm `runner` (shared cache) for `<project-gate>` + compiled tests; full suites in CI. Verify base gate once/batch (record known baseline failures by rule/file/summary; block only new/regressed failures during fixes; full gate still required before landing), list env skips, apply Rule of Two ([rejects](../checklists/rejects.md)).
