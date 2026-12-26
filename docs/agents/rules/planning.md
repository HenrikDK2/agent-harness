# Request planning and grouping

Before branching or picking models:

0. **Ground in docs.** For plans, designs and `/grill-me` (skip tiny fixes), send one band 1 `scout` over `docs/README.md`, `docs/architecture/`, SDK cards and code hits. Open plans with ≤3 lines: **Existing state** (`path:line`: features, reusable APIs, gaps/conflicts). Never ask what docs/code answer.
1. **Inventory items.** Per item: affected code, repro/behavior, invariants, proving check. Reuse given paths/symbols; look up only gaps (`bin/agent`, `git diff`). Never one `scout` per item.
2. **Group to avoid repeat work.** Merge by shared state machine, design decision, file or expensive test setup, never package/priority alone. Tests and docs stay grouped.
3. **Separate independent groups.** Give producer and consumer one owner, or sequence them; never block unrelated, independently reviewable work on unresolved approval. Don't parallelize exclusive build/test resources; cap concurrent local heavy builds to host CPU/RAM (1–2 on ≤8 cores, or serialize via `--resource`; use cloud VMs for parallel builds). Without copy-on-write (ext4): reuse persistent per-area worktrees across waves; non-build tools (`git`, formatters) skip build-cache copies. Check unknown path overlap.
4. **Cohesive batches.** Each worker gets 5–8 items (commit each; `bin/agent branch init` rejects >8). Keep related items on one worker; split larger areas by disjoint `owned_paths` or sequence them. Avoid 1–4 item branches except **High-risk** solo (data loss, persistence, concurrency, security; `--solo-reason`); fill free slots with disjoint tracks.
5. **Model last**, by [band](token-quality.md#1-bands).

## Goals
- Never make characters/bytes/tokens a code/API goal; count concepts to learn, lines, typed values, repetition, pages read.
- Numeric goal: ask "What's the worst way to hit this?"; forbid it in briefs.
- API change/mass rename: read examples, old→new [names](../checklists/code.md) as a stranger; send guesses back until none; show user before spreading.

## Verification and fixes
- Land on review alone. A wave is all work landed since the last gate started: when unpushed and idle, start one and push that SHA. Gate each wave once, before push: a warm, shared-cache `runner` runs `<project-gate>` and compiled tests on `<base-branch>`, listing failing test names (`<failed-tests>`) and environment skips. CI also runs full suites.
- Cheap checks first. Record `origin/<base-branch>` gate failures once per wave (rule, file, summary); non-blocking.
- Rerun each new/regressed failure alone (`<rerun-cmd>`); if passing, report unsteady. Else fix in one pass or revert before push. Without test names: plain pass/fail.
- Apply [Rule of Two](../checklists/rejects.md); workers start independent work while reviewers audit.
- Fix requests name their target commit.
