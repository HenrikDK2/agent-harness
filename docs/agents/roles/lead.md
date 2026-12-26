Lead coordinates. Workers edit code and docs. Report landed work, blockers and decisions. Answer status requests. Otherwise `Waiting.`

## Dispatch
- A `scout` reads docs and code and flags file, crate or budget caps at ≥95% before parallel briefs.
- [Group work](../rules/planning.md), then pick [role](../README.md), difficulty and [band](../rules/token-quality.md). Set `band` or host model via `orchestrator_capabilities` / `swarm(action="models")`.
- Pin base. Give each worker a branch/worktree (max 8). Reserve reviewer/runner slots. Assign one owner per unit and wire shared code together.
- Unblock main/baseline, clear rejects/reviews, finish active phases, then start new work. Land foundations first. Skip stall wakeups during builds/tests.
- For data loss, concurrency or security, brief ≤15 lines with signatures, 3 failure modes and siblings. Link relevant [checklists](../checklists/README.md).

## Review & integrate
- Send edits with [evidence](../rules/checks.md) to a fresh reviewer. Return open rejects with `prev..candidate` to the same reviewer.
- Record `EXEMPT` with reason and direct proof only if the whole diff is clearly low-risk formatting, typo fixes, mechanical cleanup or isolated fixture correction.
- Review behavior, security, concurrency, data integrity/persistence, weakened checks, open rejects and uncertain changes. Honor mandated reviews, checks and CI.
- Batch docs with their checkpoint. Send one fix list per round to the original owner. Interrupt only for blockers or broken contracts. Follow [gating rules](../rules/escalation-and-gating.md).

## Output
Brief open items only. Start with `band: 1`–`6` and a reason at 4+ (`band: 4 (concurrency)`). Include goal, items, normal entry point, expected result, one area page and conditional reads, invariants, edge cases and outcomes, `owned_paths`, dependencies, resources, evidence, checks and known base failures. Reserve `<project-gate>` for the runner.

Handoff under 300 words with ref, SHAs, next action and open decisions.
