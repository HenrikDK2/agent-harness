# Token and quality rules

Cut tokens and review rounds via grouping, post-grouping routing, design gates, masking, and deterministic checks.

## 1. Three-band cascade routing
Group and sequence via [planning](planning.md) first, then pick role and `band` (`1`/`2`/`3`). **Own provider only:** spawn subagents on your active provider (never cross-provider models like `opus` from another provider) unless the user explicitly specifies one:
- **Band 1 (`runner`, `scout`, Band 1 `reviewer`):** mechanical fixes (bounds/terminators/`EINTR`), batched docs/config edits, post-ACCEPT rebases, clean merges, gate reruns, lookups, docs-only reviews.
- **Band 2 (`worker`, `reviewer`, Band 2 `scout`):** **default for code and reviews** with clear guidelines and cohesive scope (fixes, multi-file features, wiring, facades, batches, refactors, perf tuning, claim-disproof, standard/delta reviews, deterministic text/code/API [ref](../checklists/reference-parity.md) reviews; escalate on ambiguity).
- **Band 3 (`lead`, `worker-big`, Band 3 `reviewer`):** **content-gated:** ambiguous/open-ended guidelines, sprawling/coupled scope, complex security (memory-safety/auth/lock/firewall/privilege), concurrency/crafted-input/flaky-timing, [SOTA audit](../checklists/sota-audit.md) (`#xhigh`), perceptual [ref](../checklists/reference-parity.md) reviews (visual/UI/audio/motion), takeover (2nd `REJECT`/heavy findings), or `ESCALATE BAND`. After two `worker-big` rejects, rethink with Band 2 `scout`.

## 2. Design gate & JSON ledger
For `worker-big`, Band 3, `#xhigh`, or multi-module/stateful branches, record a <=15-line `bin/branch contract`; code only after approval (or embedded contract). Track state, deps, and exclusive resources in `bin/branch`.

## 3. Cache, masking & telemetry
- Keep static prompts first; never inject dates/hashes into system prompts.
- `.opencode/compact/` masks bulky outputs in 5-turn cache-safe chunks (path emitted once), breaks 3x/5x failing loops and unchanged reads, routes by Band with quota failover (`routes.jsonl`), compacts at 90k (Haiku) / 200k, and logs `bin/branch metrics`.

## 4. Cheap verifiers & batch hygiene
- Workers run non-compiled checks (<10 s) and skip heavy builds, `<project-gate>`, and mutation checks (except warm-build speed tuning); `reviewer` audits diffs in parallel while workers start the next independent phase.
- Batch `ACCEPT`ed groups into one warm-build `runner` (shared cache) for `<project-gate>` and compiled tests; full suites run in CI. Verify base gate once/batch, list env skips in briefs, and apply the Rule of Two ([rejects](../checklists/rejects.md)).
