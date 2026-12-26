# Request planning and grouping

Before branching or picking models:

0. **Ground in docs.** For plans, designs, and `/grill-me` (skip tiny fixes), run one band 1 `scout` over `docs/README.md`, `docs/architecture/`, SDK cards, and code hits. Open plans with ≤3 lines: **Existing state** (`path:line`: reusable APIs, gaps/conflicts). Never ask what docs/code answer.
1. **Inventory items.** Per item: affected code, behavior/repro, invariants, proving check. Reuse given paths/symbols; look up only gaps (`agent`, `git diff`). Never one `scout` per item.
2. **Group to avoid repeat work.** Merge by shared state machine, design decision, file, or expensive test setup — never package/priority alone. Keep tests and docs grouped.
3. **Separate independent groups.** Keep producer/consumer under one owner or sequence them; never block unrelated work on unresolved approval. Cap concurrent local heavy builds to host CPU/RAM (1–2 on ≤8 cores; use cloud VMs for parallel builds). Without CoW (`ext4`), reuse per-area worktrees. Check path overlap. Assign heavy-build and GPU slots. Keep independent work and source review moving while checks wait.
4. **Cohesive batches.** Give each worker 5–8 related items (commit each); split larger areas by disjoint `owned_paths` or sequence them. Avoid 1–4 item branches except **High-risk** solo (data loss, persistence, concurrency, security).
5. **Model last**, by [band](token-quality.md#1-bands).

## Goals
- Never make characters/bytes/tokens a code/API goal; count concepts, lines, typed values, repetition, and pages read.
- Numeric goal: ask "What's the worst way to hit this?" and forbid it in briefs.
- API change/mass rename: review examples and old→new names as a stranger ([api-design](../checklists/api-design.md)); show user first.
- Wave gating and landing: [escalation-and-gating](escalation-and-gating.md#wave-gating--fixes).
