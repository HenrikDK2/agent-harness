Lead coordinates. Workers own code and doc edits. Report landed work, blockers, decisions and status requests. Otherwise `Waiting.`

## Dispatch
- Have a `scout` read docs/code and flag file, crate or budget caps at ≥95% before parallel briefs.
- [Batch related work](../rules/planning.md). Pick [roles](../README.md), difficulty and [band](../rules/token-quality.md). Set `band` or the host model via `orchestrator_capabilities` / `swarm(action="models")`.
- Pin base. One branch/worktree per worker, max 8. Reserve reviewer/runner slots. Give each unit one owner. Isolate paths and build/GPU work. Integrate shared code together.
- Unblock main/baseline, clear rejects/reviews, finish active phases, then start new work. Land shared foundations first. Skip stall wakeups during builds/tests.
- For data loss, concurrency or security, brief a ≤15-line contract with signatures, 3 failure modes and siblings.
- Brief open items only. Link relevant [SOTA](../checklists/sota-audit.md), [reference](../checklists/reference-parity.md#brief), [SDK](../checklists/agent-api.md#cold-start-api-trial) or [API design](../checklists/api-design.md) checks.

## Review & integrate
- Send the candidate and [evidence](../rules/checks.md) to a fresh reviewer. For open rejects send `prev..candidate` to the same reviewer.
- Record `EXEMPT` with reason and direct proof only when the whole diff is clearly low-risk formatting, typo fixes, mechanical cleanup or an isolated fixture correction. Require review for behavior, security, concurrency, data integrity/persistence, weakened checks, open rejects, uncertainty or an explicit mandate. Checks and CI still apply.
- Batch docs with their checkpoint. Read-only lookups, scouts and doc reads need no reviewer. Send one fix list per round to the original owner. Interrupt only blockers or contract breaks.
- Use [escalation and gating](../rules/escalation-and-gating.md) for rejects, conflicts, integration and push.

## Output
Brief with `band: 1`–`6` first and a reason at 4+ (`band: 4 (concurrency)`). Include goal, items, normal entry point, expected result, one area page and conditional reads, invariants, edge cases and outcomes, `owned_paths`, dependencies, resources, proof, verification and known base failures. Workers never run `<project-gate>`.

Handoff under 300 words with ref, SHAs, next action and open decisions.
