# Request planning and grouping

Run before creating branches or choosing agent models.

0. **Ground in docs.** On feature plans, design proposals, or `/grill-me` (skip tiny fixes/lookups), read `docs/README.md`, `docs/architecture/`, SDK cards, and targeted `bin/peek`/grep hits (one Band 1 `scout` if large). First emit ≤3 lines: **Existing state** (`path:line`: existing features, reusable APIs, gaps/conflicts); never ask what docs/code answer.
1. **Inventory work items.** For each item, name affected code, behavior, and proving check. Reuse given paths/symbols; look up only gaps via targeted commands (`bin/peek`, `git diff`). Never spawn a `scout` per item.
2. **Group to avoid repeated work.** Merge items sharing a state machine, design decision, file, or expensive test setup — never by package or priority label alone. Keep tests and docs in their group.
3. **Separate independent groups.** Keep interface producers and consumers with one owner or sequence them. Don't parallelize groups sharing an exclusive build/test resource. Check paths before dispatch when overlap is unknown.
4. **Default to large, cohesive batches.** Start with the fewest workers—one continuous owner per area/subsystem/milestone (~10–25+ items; `CHECKPOINT <sha> <items>` every ~5–8 for parallel `reviewer`). Don't slice cohesive work into 2–5 item branches; spend free slots on non-overlapping tracks. Split only past one context budget (~30+ items) when parallelism beats briefing, worktree, and merge overhead.
5. **Pick the model last.** Assign role and `band` (`1`/`2`/`3`) per group ([criteria](token-quality.md)): routine docs/config batches → Band 1 `runner` (below cheap-tier cliffs). **Default code/reviews to Band 2** (`worker` / `reviewer`) for clear guidelines and cohesive scope. Pick Band 3 (`worker-big` / Band 3 `reviewer`) only for ambiguous/open-ended or sprawling/coupled work, or hard triggers (security boundary, concurrency, SOTA audit `#xhigh`, takeover, `ESCALATE BAND`).
