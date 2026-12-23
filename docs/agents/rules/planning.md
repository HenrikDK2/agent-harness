# Request planning and grouping

Before creating branches or picking models:

0. **Ground in docs.** On feature plans, designs, `/grill-me` (skip tiny fixes/lookups), send one band 1 `scout` over `docs/README.md`, `docs/architecture/`, SDK cards and code hits. Open the plan with ≤3 lines: **Existing state** (`path:line`: existing features, reusable APIs, gaps/conflicts). Never ask what docs/code answer.
1. **Inventory items.** Per item: affected code, repro/behavior, invariants, proving check. Reuse given paths/symbols; look up gaps only (`bin/agent`, `git diff`). Never 1 `scout`/item.
2. **Group to avoid repeat work.** Merge by shared state machine, design decision, file, or expensive test setup—never package/priority alone. Keep tests + docs in group.
3. **Separate independent groups.** Keep producer/consumer with one owner or sequence them; never mix unrelated/independently reviewable work behind an unresolved approval. Don’t parallelize shared exclusive build/test resources. Check paths when overlap is unknown.
4. **Cohesive batches.** Each worker gets 5–8 items (commit each; `bin/branch init` rejects more than 8). Group related items to one worker, then split a larger area into several workers of 5–8 items, each with disjoint `owned_paths` or run in sequence. Avoid 1–4 item branches (except **High-risk** solo: data loss, persistence, concurrency, security, with `--solo-reason`); fill free slots with other disjoint tracks.
5. **Model last.** Judge the difficulty, then pick the lowest [band](token-quality.md#1-bands) you expect to pass the first time. Pick the review band separately, by risk.

## Verification and fixes
- Land on review alone. A wave is what landed since the last gate began: whenever landed work is unpushed and no gate runs, start one and push that SHA. Gate each wave once, before push: a warm `runner` with a shared cache runs `<project-gate>` and compiled tests on `<base-branch>`, lists failing test names (`<failed-tests>`) and environment skips. Full suites also run in CI.
- Cheap checks first. Record `origin/<base-branch>` gate failures once per wave (rule, file, summary); they don't block.
- Rerun each new or regressed failure alone (`<rerun-cmd>`); it passes → report as unsteady. Else fix in one pass or revert that change before push. Without test names: plain pass/fail.
- Apply the [Rule of Two](../checklists/rejects.md). Reviewers audit diffs while workers start the next independent phase.
- Each fix request names the commit it applies to.
