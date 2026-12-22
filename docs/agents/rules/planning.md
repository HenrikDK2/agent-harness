# Request planning and grouping

Before creating branches or picking models:

0. **Ground in docs.** On feature plans, designs, `/grill-me` (skip tiny fixes/lookups), read `docs/README.md`, `docs/architecture/`, SDK cards, targeted `bin/agent find` hits (1 band 1 `scout` if large). Open the plan with ≤3 lines: **Existing state** (`path:line`: existing features, reusable APIs, gaps/conflicts). Never ask what docs/code answer.
1. **Inventory items.** Per item: affected code, repro/behavior, invariants, proving check. Reuse given paths/symbols; look up gaps only (`bin/agent`, `git diff`). Never 1 `scout`/item.
2. **Group to avoid repeat work.** Merge by shared state machine, design decision, file, or expensive test setup—never package/priority alone. Keep tests + docs in group.
3. **Separate independent groups.** Keep producer/consumer with one owner or sequence them; never mix unrelated/independently reviewable work behind an unresolved approval. Don’t parallelize shared exclusive build/test resources. Check paths when overlap is unknown.
4. **Cohesive batches.** Fewest workers—1 continuous owner/area (~10–25+ items; `CHECKPOINT <sha> <items>` every ~5–8 for parallel `reviewer`). Avoid 2–5 item branches (except **High-risk** solo: data loss, persistence, concurrency, security); fill free slots with disjoint tracks. Split only past ~30+ items when parallelism beats overhead.
5. **Model last.** Judge the difficulty, then pick the lowest [band](token-quality.md#1-bands) you expect to pass the first time. Pick the review band separately, by risk.

## Verification and fixes
- Cheap checks first. Check the base gate once per batch; record known failures by rule, file and summary. Block only new or regressed failures during fixes; require the full gate before landing. List environment skips and apply the [Rule of Two](../checklists/rejects.md).
- Workers run non-compiling checks (<10s) and Cargo checks of single packages. They skip heavy builds, whole workspaces, `<project-gate>` and mutation checks, except for warm-build tuning.
- Batch `ACCEPT`ed groups in one warm `runner` with a shared cache for `<project-gate>` and compiled tests. Run full suites in CI. Reviewers audit diffs while workers start the next independent phase.
- Each fix request names the commit it applies to.
