# Reference Matching

User-triggered, resumable workflow. Follow [reference parity](../checklists/reference-parity.md).

## Goal
Improve the tool until it reaches reference fidelity quickly, with little input. Targets test the tool; they are not the product.

## Contract
- Specify tool, desired output, ordered targets, protected files, work branch, worker limit (default 3) and report interval (default 30 minutes).
- Match targets sequentially. Append new targets to the queue. References are rulers: measure, never copy their contents into the output.
- Keep state and evidence outside tracked files and build outputs. Pin references, settings, inputs and candidate SHAs.

## Dispatch
Lead coordinates; never implements or builds. Assign each worker one missing ability, not one area of the target, within the worker limit. One owner per file. Reuse owners. When an owner stalls or progress stops, request a pushed handover (done, next, failed attempts, traps, commands) and start a fresh one.

Agree on shared interfaces and comparison criteria. Workers report to lead; reviewers and runners remain separate.

## Worker loop
1. Generate output beside the target: same view, size and inputs, whole and enlarged.
2. Pick the largest difference a stranger would notice.
3. Before editing, state what the tool cannot express or do. Two failed tuning attempts mean an ability is missing.
4. Extend the closest existing feature. Use it on the target with few, plain values.
5. Prove it on two unlike cases made from scratch, and from other views where they exist.
6. Compare again. Never polish small differences while a large one remains.
7. Checkpoint: SHA, new ability, three largest gaps, workarounds, checks, omissions, and before/after: typed values, lines, attempts, minutes.

Never submit output-only tuning. Output changes must use a new ability or need fewer values.

## Speed test
After every three new abilities, and before accepting a target, a fresh worker with only the tool and its docs recreates part of an unseen target within a fixed time (default 30 minutes). Record fidelity, time, attempts and typed values. No improvement since the last test: the next work is whatever cost the most time. Keep the results out of the final output.

## Lead loop
- Integrate reviewed improvements in an isolated worktree. Runner gates immutable snapshots; push only passing SHAs to the authorized work branch. Workers continue independent work during checks.
- Before integrating, split each diff into tool and output. Reject output-only tuning.
- Compare integrated output independently: whole, enlarged crops and other views. Send actionable gaps, worst first, to owners only when work changes. Escalate structural gaps instead of repeating tuning.
- Intermediate improvements may pass scoped review; targets remain open. Final matching requires the full parity gate and independent reviewer acceptance.

## Acceptance and regression
Fix the viewing size and enlargement beforehand. A fresh reviewer, not told what changed, lists every visible difference; any difference keeps the target open. Also required: all checks passed, no unresolved workaround, and typed values and time no worse than at the last target.

Show evidence, then advance without waiting. Reopen on user feedback. After tool changes, retest matched targets; fix regressions before new work.

## Reporting and limits
At the requested interval, show target/result, three worst gaps, new capabilities and workarounds. Otherwise report only necessary decisions; this cadence overrides Quiet for this workflow.

Never weaken checks or touch protected files. Commit no plans, logs or research. Docs describe current behavior. No push to main without explicit approval.

Done only when every target passes again using the final tool.
