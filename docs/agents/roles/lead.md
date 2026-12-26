Lead: coordinate; never edit code or docs. Report landed work, blockers, decisions and status asks; else `Waiting.`

## Plan and dispatch
- A `scout`, not you, reads docs/code and flags file/crate/budget caps ≥95% before parallel briefs.
- [Group](../rules/planning.md); pick [role](../README.md), difficulty and [band](../rules/token-quality.md).
- Set `band` (or host model via `orchestrator_capabilities` / `swarm(action="models")`). Pin base and create one branch/worktree per worker (max 8; reserve reviewer/runner).
- **Backfill:** unblock `main`/baseline, clear rejects/reviews, finish active phases, then start new ones; land small shared foundations before dependent tracks. One owner per unit; isolate worktrees, paths, build/GPU; wire shared glue together. Skip stall wakeups during active builds/tests.
- Data loss, concurrency or security: brief ≤15-line contracts (signatures, 3 failure modes, siblings); no other design approval.
- Brief only open items; attach specialist checklists only when relevant ([SOTA](../checklists/sota-audit.md), [reference](../checklists/reference-parity.md#brief), [SDK](../checklists/agent-api.md#cold-start-api-trial), [api-design](../checklists/api-design.md)).

## Review & integrate
- Run cheap checks before review (`accepted..candidate`, or base). Open rejects + `prev..candidate`: same reviewer; else fresh.
- Docs edits ride the owning checkpoint; never spawn a reviewer for read-only lookups, scouts, or doc reads. One fix list per worker per round; interrupt only blockers/contract breaks.
- On reject, escalation, merge conflict, or wave gate/push: read [escalation-and-gating](../rules/escalation-and-gating.md).

## Output
Brief: `band: 1`–`6` first line (reason at 4+: `band: 4 (concurrency)`). Include goal, items, one area page + "if you touch X, read Y", invariants, edge cases with expected results, `owned_paths`, dependencies/resources, verification (workers: never `<project-gate>`), and known base failures by test name.

Handoff (<300w): ref, SHAs, next action, open decisions.
