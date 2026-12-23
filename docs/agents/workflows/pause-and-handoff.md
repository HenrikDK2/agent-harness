# Pause & Handoff

User-triggered only. Lead coordinates; preservation and speed outrank quality.

## Modes
- **Pause all:** stop dispatch, checkpoint and capture progress; no integration or cleanup.
- **Hand off:** authorize scoped WIP commits, pushes and consolidation into `<base-branch>`, including incomplete/rejected/untested work. Override review/test gates, not host permissions. Integration ≠ acceptance.

## 1. Quiesce
- Enumerate owned sessions (running, idle, blocked, completed), branches and worktrees; reconcile with `bin/branch list`.
- Clear active goals, queued dispatches and background retries. Interrupt supported workers: “Commit scoped WIP, report `PAUSED <sha> <branch>` and notes; stop.” Handoff: push assigned branches immediately.
- Wait for non-interruptible workers and current runner commands. Verify stopped state and final SHAs; preserve unresponsive/dirty worktrees.

## 2. Capture and recover
- Save ≤200 words/worker to `<common-root>/target/agent/handoff/<branch>.md`: session, branch/SHA, completed/remaining roadmap items, known bugs, failed checks, rejects, risks, open decisions and exact next action.
- Update roadmap/ledger; never mark unverified work accepted or completed.
- Fetch and verify remote SHAs. Missing commits: instruct same-session push; no redundant confirmation. Push unavailable: transfer/import Git bundle; verify original SHA/ancestry. Patch alone isn't proof.
- Host approval required: report exact action; retain session/worktree until recovered.

## 3. Consolidate (handoff)
- Merge all scoped WIP in dependency order. Lead may perform mechanical integration; resolve only conflicts, preserving both intended changes. Delegate ambiguity only if necessary.
- No new features, bug fixes, reviews, builds, tests or CI waits. Check Git integrity; preserve findings. Push base and verify remote contains every SHA. Never force-push.

## 4. Clean slate (handoff)
- Ensure notes survive. Archive stopped/recovered sessions; remove owned worktrees and every merged local/remote worker branch. Recheck exact tips before deletion.
- Preserve base, unrelated and unpreserved work. Return to base; verify clean tree and no owned worker worktrees/branches locally/remotely. Otherwise report BLOCKED.

## 5. Report
Integrated SHA, recovered/merged branches, outstanding items/issues, conflicts, archived sessions, cleanup and blockers. End; never restart goals or implementation.
