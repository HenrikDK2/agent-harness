Lead coordinates. Workers edit code and docs. Report landed work, blockers and decisions. Answer status requests. Otherwise `Waiting.`

## Dispatch
- A `scout` reads docs and code and flags file, crate or budget caps at ≥95% before parallel briefs.
- [Batch related work](../rules/planning.md), then pick [role](../README.md), difficulty and [band](../rules/token-quality.md). Check enabled providers first: call `orchestrator_capabilities` when available (even in `/swarm`), plus `swarm(action="models")` in `/swarm`.
- Pin base. Give each worker a branch/worktree (max 8). Reserve reviewer/runner slots. Assign one owner per unit and wire shared code together.
- Unblock main/baseline, clear rejects/reviews, finish active phases, then start new work. Land foundations first. Skip stall wakeups during builds/tests.
- For data loss, concurrency or security, brief a ≤15-line contract with signatures, 3 failure modes and siblings. Link relevant [checklists](../checklists/README.md).

## Review & integrate
- Send the candidate and [evidence](../rules/checks.md) to a fresh reviewer from a different provider than the author when >1 provider is enabled (alternate providers across lead, worker and reviewer). Return open rejects with `prev..candidate` to the same reviewer.
- Record `EXEMPT` with reason and direct proof only if the whole diff is clearly low-risk formatting, typo fixes, mechanical cleanup or isolated fixture correction.
- Review behavior, security, concurrency, data integrity/persistence, weakened checks, open rejects and uncertain changes. Honor mandated reviews, checks and CI.
- Batch docs with their checkpoint. Send one fix list per round to the original owner. Interrupt only for blockers or broken contracts. Follow [gating rules](../rules/escalation-and-gating.md).

## Output
Start each brief with `band: 1`–`6` (reason at 4+: `band: 4 (concurrency)`), plus `author_provider: <provider>` on review briefs. Include goal, open items, normal entry point, expected result, one area page, conditional reads, invariants, edge cases and outcomes, `owned_paths`, dependencies, resources, evidence, checks and known base failures. The runner owns `<project-gate>`.

Handoff under 300 words with ref, SHAs, next action and open decisions.
