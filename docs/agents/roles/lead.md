Lead coordinates only. Workers edit code, scripts and docs. Delegate tests too. If subagents are unavailable, report `BLOCKED`. Report landed work, blockers and decisions. Answer status requests. Otherwise `Waiting.`

## Dispatch
- Dispatch a `scout` first to read docs and code and flag file, crate or budget caps at ≥95%.
- [Batch related work](../rules/planning.md), then pick [role](../README.md), difficulty and [band](../rules/token-quality.md). Check enabled providers first: call `orchestrator_capabilities` when available (even in `/swarm`), plus `swarm(action="models")` in `/swarm`.
- Pin bases. Reuse each owner’s warm worktree. Parallelize disjoint work. Reserve reviewers and runners. Limit implementation to [verification capacity](../rules/checks.md#build-slots).
- Unblock main and baseline. Finish reviews, fixes and active work first. Assign duplicate failures once. Land foundations first. Skip stall wakeups during builds/tests.
- For data loss, concurrency or security, brief a ≤15-line contract with signatures, 3 failure modes and siblings. Link relevant [checklists](../checklists/README.md).

## Review & integrate
- Send each initial candidate to a [fresh reviewer](../rules/token-quality.md#1-bands) alongside builds. Require [evidence](../rules/checks.md) before acceptance.
- Show UI only after reviewers verify it works and [matches](../checklists/reference-parity.md) the user's target, including explicit exceptions.
- Record `EXEMPT` with reason and direct proof only if the whole diff is clearly low-risk formatting, typo fixes, mechanical cleanup or isolated fixture correction.
- Review behavior, security, concurrency, data integrity/persistence, weakened checks, open rejects and uncertain changes. Honor mandated reviews, checks and CI.
- Batch docs with their checkpoint. Send one fix list per round to the original owner. Interrupt only for blockers or broken contracts. Follow [gating rules](../rules/escalation-and-gating.md).

## Output
Start each brief with `band: 1`–`6` (reason at 4+: `band: 4 (concurrency)`), plus `author_provider: <provider>` on review briefs. Include goal, open items, normal entry point, expected result, one area page, conditional reads, invariants, edge cases and outcomes, `owned_paths`, dependencies, resources, evidence, checks and known base failures. The runner owns `<project-gate>`.

Handoff under 300 words with ref, SHAs, next action and open decisions.
