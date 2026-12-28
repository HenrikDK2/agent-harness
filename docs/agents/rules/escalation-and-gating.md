# Escalation, rejects & wave gating

For `lead` when handling a reject/escalation or gating a wave before push (not needed at startup).

## Escalation & rejects

- `ESCALATE BAND`: raise the [review band](token-quality.md#2-reviewer-routing) in the same thread, preserving independence. If the host cannot route it there, report `BLOCKED <band>` and continue disjoint work.
- `ESCALATE EVIDENCE`: run an exact-SHA warm-runner check, then return to the same reviewer. Neither escalation accepts.
- After fixes or a base change, recreate the squash on the current base and refresh invalidated evidence. Within the batch only, send `git diff <prev> <candidate>`, both base SHAs and open rejects to the same reviewer thread. Recheck fixes and new risks.
- One same-owner fix pass (ordinary/`tuning`), then a fresh owner +1 band. If a worker repeatedly stops at setup without attempting execution, reassign promptly.
- Structural reference rejects: band 4 or research + contract; after two, escalate to the user with side-by-side evidence.
- Other two heavy rejects: band 3 `scout` ([Rule of Two](../checklists/rejects.md), log SHAs).
- The original owner resolves conflicts. The reviewer checks the delta before landing.

## Wave gating & fixes

- After review fixes, have one warm runner run `<project-gate>` and compiled tests on the candidate SHA. List failing test names (`<failed-tests>`) and environment skips. CI also runs full suites.
- Cheap checks first. Record `origin/<base-branch>` gate failures once per wave (rule, file, summary); non-blocking.
- Rerun each regression alone (`<rerun-cmd>`). Report unsteady passes. Otherwise fix in one pass or drop the failing changes before landing. Without names, report pass/fail.
- **CI fixes.** Before editing, have the runner reproduce each failed job on the failing commit. Run the workflow locally or match its commands, inputs and environment. Record a pass for each job on the fix commit before pushing. If local execution is unavailable, use an equivalent runner or report `BLOCKED <reason>`.
- Recheck exemptions and direct proof on replacement candidates. After the gate passes, verify the candidate's sole parent is still the base tip. Fast-forward `<base-branch>` only to the exact `ACCEPT` or [`EXEMPT`](../roles/lead.md#review--integrate) SHA. Remove the integration worktree after landing.
- Push `<base-branch>` after the full gate and either `ACCEPT` or `EXEMPT`, or on requested PR/handoff. Never force-push.
- Per wave, delete landed local and remote branches (never unmerged/protected/base); clean caches and drop done roadmap items pre-push.
