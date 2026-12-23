# Pause & Handoff

Run only when the user asks (for example "pause and hand off"). Never auto-start. `lead` runs it; workers only answer.

## Contract
| Item | Rule |
| --- | --- |
| **Goal** | Stop all running workers safely, capture each one's progress, merge what is accepted, fix what is not, then remove sessions and branches that are safe to remove. |
| **Controls** | **"Pause all":** interrupt and collect notes, no merges. **"Hand off":** full run below. |
| **State** | Notes: `<common-root>/target/agent/handoff/<branch>.md` (gitignored, one per worker). Roadmap items stay in the roadmap; notes never replace it. |

## 1. Interrupt
- `list_sessions` with `children: true` (cloud), and list local `worker` agents still running.
- Cloud worker: `send_message` with `priority: now`: "Pause now. Commit WIP, push the briefed branch, reply `PAUSED <sha> <branch>` with the notes below. No other work."
- Local sub-agent: it cannot be interrupted; wait for its return, then record its notes.
- Do not stop a `runner` mid-build. Let it finish the current command, then pause it.

## 2. Notes (per worker)
Each worker replies (≤200 words) and `lead` saves it to `handoff/<branch>.md`:
- **Progress:** items done (`id`, `sha`), items in progress (`id`, what remains).
- **Missing:** items not started, and what each needs.
- **Not working:** failing checks by test name, or `BLOCKED` reasons.
- **Current issues:** open rejects, risks, decisions the owner must make.
- **Next action:** the first command or step on resume.

A worker that cannot reply writes these notes itself in its branch as `HANDOFF.md`, then `lead` copies them.

## 3. Merge and fix
- Land each accepted branch: `bin/branch --branch NAME land` (per [lead](../roles/lead.md)).
- Partly done branches: `lead` fixes in place or briefs a new worker from the notes; it does not re-run finished items.
- Conflicts and failing checks go to the same worker, or to `lead` if the worker is gone.
- Gate once per wave ([verification](../rules/planning.md#verification-and-fixes)), then push `<base-branch>`.

## 4. Clean up (only when safe)
Safe means: notes saved, and the branch is landed (merged into base) or the owner has said to drop it.
1. **Sessions:** `archive_session` for each cloud worker that is safe; list any it refuses.
2. **Branches:** `bin/branch prune-remotes --apply --prefix <p>` for merged branches; `git branch -d NAME` for local ones.
3. **Not safe or refused:** keep the branch. Give the owner one code block to run, for example:
   ```bash
   git push origin --delete <branch>
   git branch -D <branch>
   ```
   Never retry a refused delete; never delete unmerged branches.

## 5. Report
One message to the user: notes saved (paths), what landed, what is still open, sessions archived, and the owner's commands for any branch left behind.
