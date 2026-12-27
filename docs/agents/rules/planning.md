# Request planning and grouping

Before branching or picking models:

0. **Ground in docs.** For plans, designs, and `/grill-me` (skip tiny fixes), run one band 1 `scout` over `docs/README.md`, `docs/architecture/`, SDK cards, and code hits. Open plans with ≤3 lines: **Existing state** (`path:line`: reusable APIs, gaps/conflicts). Never ask what docs/code answer.
1. **Inventory items.** Per item: affected code, behavior/repro, invariants, proving check. Reuse given paths/symbols; look up only gaps (`agent`, `git diff`). Never one `scout` per item.
2. **Group related work.** Use decoupled crates or modules for features that share a state machine, design decision, files or costly test setup. Keep related tests and docs together. Package or priority alone is insufficient.
3. **Assign disjoint paths.** List reserved paths (shared wiring, `Cargo.lock`, generated reference docs) and assign one owner to update them at integration. Keep producers and consumers under one owner or sequence them. Proceed with unrelated work while approvals are pending. Reuse per-area worktrees without CoW, assign GPU slots and use cloud VMs for more build capacity.
4. **Cohesive batches.** Give each worker 5–8 related items (commit each); split larger areas by disjoint `owned_paths` or sequence them. Avoid 1–4 item branches except **High-risk** solo (data loss, persistence, concurrency, security).
5. **Model last**, by [band](token-quality.md#1-bands).

## Goals
- Never make characters/bytes/tokens a code/API goal; count concepts, lines, typed values, repetition, and pages read.
- Numeric goal: ask "What's the worst way to hit this?" and forbid it in briefs.
- For mass renames, review the old→new names as an outside user and show them to the user first.
- Wave gating and landing: [escalation-and-gating](escalation-and-gating.md#wave-gating--fixes).

## Spec-first API review

Pause only for cross-boundary or public API changes, including CLI, DSL and on-disk formats. Follow the [API checklist](../checklists/api-design.md#public-apis--naming) and show the user the spec before changing callers. Otherwise record the contract inline in the wave brief and proceed.
