# Escalation, rejects & wave gating

For leads handling escalations or landing batches.

## Escalation & rejects

- `ESCALATE BAND`: raise the [review band](token-quality.md#2-reviewer-routing) in the same thread, preserving independence. If the host cannot route it there, report `BLOCKED <band>` and continue disjoint work.
- `ESCALATE EVIDENCE`: run an exact-SHA warm-runner check, then return to the same reviewer. Neither escalation accepts.
- After fixes or a base change, recreate the squash on the current base and refresh invalidated evidence. Within the batch only, send `git diff <prev> <candidate>`, both base SHAs and open rejects to the same reviewer thread. Recheck fixes and new risks.
- One same-owner fix pass (ordinary/`tuning`), then a fresh owner +1 band. If a worker repeatedly stops at setup without attempting execution, reassign promptly.
- Structural reference rejects: band 4 or research + contract; after two, escalate to the user with side-by-side evidence.
- Other two heavy rejects: band 3 `scout` ([Rule of Two](../checklists/rejects.md), log SHAs).
- The original owner resolves conflicts. The reviewer checks the delta before landing.

## Wave gating & fixes

- After fixes and review, use one warm runner for one final gate on the clean candidate. Include `<project-gate>` and compiled tests. Follow [local main protection](../../guides/agent/README.md#protect-local-main) where installed. List failures (`<failed-tests>`) and environment skips. CI runs full suites.
- Cheap checks first. Record baseline failures once per wave (rule, file, summary). Never waive a failed gate.
- Rerun regressions alone (`<rerun-cmd>`). Report unsteady passes. Otherwise fix together or defer failing changes. Without names, report pass/fail.
- **CI fixes.** Before editing, have the runner reproduce each failed job on the failing commit. Run the workflow locally or match its commands, inputs and environment. Record a pass for each job on the fix commit before pushing. If local execution is unavailable, use an equivalent runner or report `BLOCKED <reason>`.
- After a passing gate, verify the sole parent is still the base tip. Fast-forward `main` only to the exact `ACCEPT` SHA. Outside `main`, the exact `ACCEPT` or [`EXEMPT`](../roles/lead.md#review--integrate) SHA may land; renew exemption proof for every replacement.
- Publish only with explicit user approval. PRs and handoffs never waive landing requirements.
- Remove the integration worktree after landing. Clean caches and retire completed roadmap items. With approval, delete landed branches only (never protected or base).
