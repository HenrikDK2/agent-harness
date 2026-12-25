# Request planning and grouping

Before creating branches or picking models:

0. **Ground in docs.** For feature plans, designs and `/grill-me` (skip tiny fixes/lookups), send one band 1 `scout` over `docs/README.md`, `docs/architecture/`, SDK cards and code hits. Open the plan with ≤3 lines: **Existing state** (`path:line`: features, reusable APIs, gaps/conflicts). Never ask what docs/code answer.
1. **Inventory items.** Per item: affected code, repro/behavior, invariants, proving check. Reuse given paths/symbols; look up only gaps (`bin/agent`, `git diff`). Never one `scout` per item.
2. **Group to avoid repeat work.** Merge by shared state machine, design decision, file or expensive test setup, never package/priority alone. Keep tests and docs in the group.
3. **Separate independent groups.** Give producer and consumer one owner, or sequence them; never put unrelated or independently reviewable work behind an unresolved approval. Don't parallelize exclusive build/test resources. Check paths when overlap is unknown.
4. **Cohesive batches.** Each worker gets 5–8 items (commit each; `bin/branch init` rejects more than 8). Give related items to one worker; split a larger area across workers with disjoint `owned_paths`, or run them in sequence. Avoid 1–4 item branches except **High-risk** solo (data loss, persistence, concurrency, security; `--solo-reason`); fill free slots with other disjoint tracks.
5. **Model last**, by [band](token-quality.md#1-bands).

## Goals
- Never make characters/bytes/tokens a code/API goal; count concepts to learn, lines, typed values, repetition, pages read.
- Numeric goal: ask "What is the worst way to reach this number?"; forbid that in briefs.
- API change/mass rename: read examples, old→new [names](../checklists/code.md) as a stranger; send guesses back until none; show user before spreading.

## Verification and fixes
- Land on review alone. A wave is what landed since the last gate began: when landed work is unpushed and no gate runs, start one and push that SHA. Gate each wave once, before push: a warm `runner` with a shared cache runs `<project-gate>` and compiled tests on `<base-branch>`, listing failing test names (`<failed-tests>`) and environment skips. Full suites also run in CI.
- Cheap checks first. Record `origin/<base-branch>` gate failures once per wave (rule, file, summary); they don't block.
- Rerun each new or regressed failure alone (`<rerun-cmd>`); if it passes, report it as unsteady. Else fix in one pass or revert that change before push. Without test names: plain pass/fail.
- Apply [Rule of Two](../checklists/rejects.md); workers start independent work while reviewers audit.
- Each fix request names the commit it applies to.
