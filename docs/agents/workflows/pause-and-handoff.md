# Pause & Handoff

User-triggered only. `lead` coordinates. Prioritize speed, preservation of work, and a clean slate over code quality.

## Modes
- **Pause all:** stop agents and capture progress; no integration or cleanup.
- **Hand off:** consolidate all work into `<base-branch>`, including incomplete, rejected and untested changes. This explicitly overrides normal review and verification gates. Integration does not imply acceptance.

## 1. Pause
- Stop new dispatches. Enumerate active workers and reconcile with `bin/branch list`.
- Interrupt supported sessions: “Pause now. Commit scoped WIP, push if authorized, report `PAUSED <sha> <branch>` and handoff notes. Stop.”
- Wait for non-interruptible workers; let runners finish current commands. Verify final SHAs and preserve unresponsive or dirty worktrees.

## 2. Capture
Save ≤200 words per worker in `<common-root>/target/agent/handoff/<branch>.md`:
- Branch, SHA, completed and remaining roadmap items.
- Known bugs, failed checks, open rejects and unresolved decisions.
- Exact next action on resume.

Update the roadmap and ledger. Never mark unverified work accepted or completed.

## 3. Consolidate
- Merge all available scoped commits into `<base-branch>` in dependency order, regardless of review or test status.
- Resolve only merge conflicts; preserve both intended changes. Lead may perform mechanical integration; delegate ambiguous conflicts only when necessary.
- No new features, bug fixes, reviews, builds, tests or CI waits. Check Git integrity and preserve all outstanding findings.
- Push the integrated base if authorized. Never force-push. Preserve blocked branches.

## 4. Clean slate (mandatory)
- Verify every worker's committed work is reachable from the integrated base and, if pushed, its remote counterpart.
- Archive all stopped worker sessions and remove their worktrees.
- Delete every handoff-owned branch, both locally and remotely, after verifying its work is preserved. Keep the destination branch and unrelated branches.
- Return to the destination branch and verify a clean working tree, no remaining worker worktrees and no handoff-owned branches locally or remotely.
- Never discard unpreserved work. If cleanup cannot finish safely, report `BLOCKED` rather than claiming a clean slate.

## 5. Report
Return integrated SHA, merged branches, outstanding roadmap items, known issues, remaining conflicts and cleanup results. End the handoff; do not resume implementation.
