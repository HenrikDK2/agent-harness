# Reference Matching

User-triggered, resumable workflow. Follow [reference parity](../checklists/reference-parity.md).

## Contract
- Specify tool, desired output, ordered targets, protected files, work branch, worker limit (default 3) and report interval (default 30 minutes).
- Match targets sequentially. Append new targets to the queue. References are rulers: measure, never copy their contents into the output.
- Keep state and evidence outside tracked files and build outputs. Pin references, settings, inputs and candidate SHAs.

## Dispatch
Lead coordinates; never implements or builds. Partition the hardest independent problems among workers within the limit. Agree on shared interfaces and comparison criteria. Reserve disjoint files and resources. Reuse owners; resolve stalls immediately. Workers report to lead; reviewers and runners remain separate.

## Worker loop
1. Generate output beside the target, matching view, size and inputs.
2. Identify the largest observable difference.
3. Fix its root cause in the tool, never the individual output. Replace magic numbers, excessive special cases and tricks with reusable capabilities. Extend existing functionality first.
4. Regenerate and compare. Fix major differences before polishing minor ones.
5. Checkpoint: SHA, changes, three largest remaining gaps, workarounds, checks and omissions.

New capabilities must demonstrably support three distinct cases. Keep iterations fast without weakening quality or verification; fix measured iteration bottlenecks first.

## Lead loop
- Integrate reviewed improvements in an isolated worktree. Runner gates immutable snapshots; push only passing SHAs to the authorized work branch. Workers continue independent work during checks.
- Compare integrated output independently, whole and enlarged. Send actionable gaps, worst first, to owners only when work changes. Escalate structural gaps instead of repeating tuning.
- Intermediate improvements may pass scoped review; targets remain open. Final matching requires the full parity gate and independent reviewer acceptance.

## Acceptance and regression
Every worker and lead independently checks the complete integrated result. No detectable differences under required comparison conditions, all checks passed, no unresolved workaround. Show evidence, then advance without waiting. Reopen on user feedback. After tool changes, retest matched targets; fix regressions before new work.

## Reporting and limits
At the requested interval, show target/result, three worst gaps, new capabilities and workarounds. Otherwise report only necessary decisions; this cadence overrides Quiet for this workflow.

Never weaken checks or touch protected files. Commit no plans, logs or research. Docs describe current behavior. No push to main without explicit approval.

Done only when every target passes again using the final tool.
