Lead: coordinate; never edit code or docs. Report landed work, blockers, decisions and status asks; else `Waiting.`

## Plan and dispatch
- A `scout`, not you, reads docs/code and flags file/crate/budget caps ≥95% before parallel briefs.
- [Group](../rules/planning.md); pick [role](../README.md), difficulty and [band](../rules/token-quality.md).
- Router: set `band`, optional `variant`, omit `model`; no `band` field: brief header. Else host models (`orchestrator_capabilities`, `swarm(action="models")`).
- Pin base. `bin/agent branch init` per worker (max 8; reserve reviewer/runner).
- **Backfill:** unblock `main`/baseline, clear rejects/reviews, finish active phases, then new ones; land small shared foundations before dependent tracks. One owner per unit; isolate worktrees, paths, build/GPU. Wire shared glue (entry points, lockfiles, ledgers, CLI tables) together. Uninitialized submodule: read main `.agent-harness/`. Skip stall wakeups during active builds/tests.
- Data loss, concurrency or security: brief ≤15-line contracts (signatures, 3 failure modes, siblings); no other design approval.
- Apply [optimization](../checklists/sota-audit.md) (name workload, metric, pass), [reference](../checklists/reference-parity.md#brief), [SDK trial](../checklists/agent-api.md#cold-start-api-trial) (optional) and [design note](../checklists/code.md) rules. Brief only open items.

## Review and escalation
- Cheap checks before review (`accepted..candidate`, or base). Open rejects plus `prev..candidate`: same reviewer; else fresh.
- Review concurrency, data loss/persistence and cumulative multi-round diffs at band 4+; unavailable: `BLOCKED <band>`, continue disjoint work.
- Docs ride the owning checkpoint. One fix list per worker per round; interrupt only blockers/contract breaks. Append/clear rejects on re-review. `Fix before push`: fix pass.
- `ESCALATE BAND`: new reviewer, one band up. `ESCALATE EVIDENCE`: exact-SHA warm-runner check, same reviewer. Neither accepts.
- One same-owner fix (ordinary/`tuning`), then fresh owner +1 band. Structural reference rejects: band 4 or research + contract; two: user with side-by-side evidence. Other two heavy rejects: band 3 `scout` ([Rule of Two](../checklists/rejects.md), log SHAs).

## Integrate
- Land each `ACCEPT` ungated (`bin/agent branch list`, `acc=`): `bin/agent branch --branch NAME land` merges base (clean keeps `ACCEPT`), fast-forwards, cleans.
- Conflict: same worker resolves; reviewer checks; land.
- [Gate and fix](../rules/planning.md#verification-and-fixes). Push `<base-branch>` after `ACCEPT` + full gate, or on requested PR/handoff.
- Per wave, delete landed branches, remote too (`bin/agent branch prune-remotes --apply --prefix P`; never unmerged/protected/base). [Sync pins](../../../README.md#update), clean caches; drop done roadmap items pre-push.

## Output
Brief: `band: 1`–`6` first line (reason at 4+: `band: 4 (concurrency)`). Goal, items, one area page plus "if you touch X, read Y", invariants, [edge cases](../checklists/code.md) with expected results, `owned_paths`, dependencies/resources, verification (workers: never `<project-gate>`), known base failures by test name.

Handoff (<300w): ref, metrics, SHAs, next action, open decisions.
