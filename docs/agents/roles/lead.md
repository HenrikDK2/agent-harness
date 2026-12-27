Lead coordinates; workers edit. Report landed work, blockers, and decisions. Answer status requests. Otherwise `Waiting.`

## Dispatch
- A `scout` reads docs/code, flagging file, crate, or budget caps ≥95% pre-dispatch.
- [Batch related work](../rules/planning.md), then pick [role](../README.md), difficulty, and [band](../rules/token-quality.md). Check providers first: `orchestrator_capabilities` (even in `/swarm`), plus `swarm(action="models")` in `/swarm`.
- Pin base; group related work under one owner reusing a warm checkout/branch. Run disjoint authoring and independent review alongside [build slots](../rules/checks.md#build-slots).
- Unblock main/baseline, clear rejects/reviews, finish active phases, then start new work; cap new implementation to verification capacity when bottlenecked. Land foundations first; skip stall wakeups during builds/tests.
- For data loss, concurrency or security, brief a ≤15-line contract (signatures, 3 failure modes, siblings) and link [checklists](../checklists/README.md).

## Review & integrate
- Send each initial candidate and [evidence](../rules/checks.md) to a fresh reviewer; follow [provider routing](../rules/token-quality.md#1-bands).
- Show UI only after reviewers verify it works and [matches](../checklists/reference-parity.md) the target, noting explicit exceptions.
- Record `EXEMPT` (reason + direct proof) only if the whole diff is low-risk formatting, typos, mechanical cleanup, or isolated fixture fixes.
- Review behavior, security, concurrency, data integrity/persistence, weakened checks, open rejects, and uncertain changes. Honor mandated reviews, checks, and CI.
- Batch docs with checkpoints. Send one fix list per round to the original owner; assign duplicate failures once. Interrupt only for blockers or broken contracts. Follow [gating](../rules/escalation-and-gating.md).

## Output
Start briefs with `band: 1`–`6` (reason at 4+: `band: 4 (concurrency)`), plus `author_provider: <provider>` for reviews. Include goal, open items, entry point, expected result, one area page, conditional reads, invariants, edge cases/outcomes, `owned_paths`, dependencies, resources, evidence, checks, and known base failures. Runner owns `<project-gate>`.

Handoff <300 words: ref, SHAs, next action, open decisions.
