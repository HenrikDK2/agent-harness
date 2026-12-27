# Escalation, rejects & wave gating

For `lead` when handling a reject/escalation or gating a wave before push (not needed at startup).

## Escalation & rejects

- Review concurrency, data loss/persistence, and cumulative multi-round diffs at band 4+; if unavailable, report `BLOCKED <band>` and continue disjoint work.
- `ESCALATE BAND`: dispatch a fresh reviewer one band higher.
- `ESCALATE EVIDENCE`: run an exact-SHA warm-runner check, then return to the same reviewer. Neither escalation accepts.
- After a review fix, send `prev..candidate` and open rejects to the same reviewer thread. Recheck prior fixes and risks introduced by the delta.
- One same-owner fix pass (ordinary/`tuning`), then a fresh owner +1 band. If a worker repeatedly stops at setup without attempting execution, reassign promptly.
- Structural reference rejects: band 4 or research + contract; after two, escalate to the user with side-by-side evidence.
- Other two heavy rejects: band 3 `scout` ([Rule of Two](../checklists/rejects.md), log SHAs).
- Conflict on land: same worker resolves; reviewer checks; then land.

## Wave gating & fixes

- Land each `ACCEPT` or recorded [`EXEMPT`](../roles/lead.md#review--integrate) before the wave gate. Merge base into the branch. A clean merge keeps `ACCEPT`. Recheck `EXEMPT` if the diff or evidence changes. Fast-forward `<base-branch>` and remove the worktree.
- After the task’s review fixes, have one warm runner run `<project-gate>` and compiled tests on `<base-branch>`, listing failing test names (`<failed-tests>`) and environment skips. CI also runs full suites.
- Cheap checks first. Record `origin/<base-branch>` gate failures once per wave (rule, file, summary); non-blocking.
- Rerun each new/regressed failure alone (`<rerun-cmd>`); if passing, report unsteady. Else fix in one pass or revert before push. Without test names: plain pass/fail.
- **CI fixes.** Before editing, have the runner reproduce each failed job on the failing commit. Run the workflow locally or match its commands, inputs and environment. Record a pass for each job on the fix commit before pushing. If local execution is unavailable, use an equivalent runner or report `BLOCKED <reason>`.
- Push `<base-branch>` after the full gate and either `ACCEPT` or `EXEMPT`, or on requested PR/handoff.
- Per wave, delete landed local and remote branches (never unmerged/protected/base); clean caches and drop done roadmap items pre-push.
