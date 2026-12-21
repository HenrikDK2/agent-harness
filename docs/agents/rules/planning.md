# Request planning and grouping

Before creating branches or picking models:

0. **Ground in docs.** On feature plans, designs, `/grill-me` (skip tiny fixes/lookups), read `docs/README.md`, `docs/architecture/`, SDK cards, targeted `bin/peek`/grep hits (1 Band 1 `scout` if large). Emit ≤3 lines: **Existing state** (`path:line`: existing features, reusable APIs, gaps/conflicts). Never ask what docs/code answer.
1. **Inventory items.** Per item: affected code, repro/behavior, invariants, proving check. Reuse given paths/symbols; look up gaps only (`bin/peek`, `git diff`). Never 1 `scout`/item.
2. **Group to avoid repeat work.** Merge by shared state machine, design decision, file, or expensive test setup—never package/priority alone. Keep tests + docs in group.
3. **Separate independent groups.** Keep producer/consumer with one owner or sequence them; never mix unrelated/independently reviewable work behind an unresolved approval. Don’t parallelize shared exclusive build/test resources. Check paths when overlap is unknown.
4. **Cohesive batches.** Fewest workers—1 continuous owner/area (~10–25+ items; `CHECKPOINT <sha> <items>` every ~5–8 for parallel `reviewer`). Avoid 2–5 item branches (except **High-risk** solo: data loss, persistence, concurrency, security); fill free slots with disjoint tracks. Split only past ~30+ items when parallelism beats overhead.
5. **Model last.** Role + `band` (`1`/`2-lite`/`2`/`3`, [criteria](token-quality.md)): routine docs/config → Band 1 `runner` (below cheap-tier cliffs). Mechanical refactors, small/clear fixes, simple features, config/CLI/UI tweaks, error propagation, pattern tests/fixtures, glue, clean conflicts → `2-lite`. **Default code/reviews → Band 2** (`worker`/`reviewer`). Band 3 (`worker-big`/Band 3 `reviewer`) only for a matching [closed allowlist tag](token-quality.md#1-three-band-cascade-routing) (`ambiguous`, `sprawling`, `security`, `concurrency`, `sota-audit`, `perceptual-ref`, `takeover`, `escalate-band`).
