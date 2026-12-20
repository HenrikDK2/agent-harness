# Parallel Audit & Optimization

Lazy-loaded, resumable workflow; never auto-start. Skip intro if explicitly requested.

## Contract
| Item | Rule |
| --- | --- |
| **Target & goal** | Ask for measurable stopping target if unset (e.g., N clean rounds). Duplicates, rejects, and unmeasured research never count. Use host goal tool, else persist in `state.json`. |
| **Modes** | Default: full repo, `audit+research+fix+verify`. Support `report-only`. Release requires **explicit authorization**. |
| **Controls** | **“Stop audits”:** end discovery/research; keep fixing backlog. **“Report only”:** no further edits. **“Stop all work”:** stop safely. |
| **Shared state** | `<common-root>/target/agent/parallel-audit/{state.json,report.md}` (gitignored, shared via git common dir). Lead owns `report.md` (or 1 writer if read-only). |

## 1. Baseline
- Record full baseline SHA and compare with checkout/diff base; preserve unrelated work.
- Agents report `worktree`, `branch`, `baseline`; verify ancestry/diff centrally.

## 2. Discovery & research (parallel)
| Track | Setup & rule |
| --- | --- |
| **Auditors (×2)** | Full scope, separate plans/initial findings. **Deep pass:** trace callers, state, edge cases, failure paths (no surface scans) for bugs, reliability, perf, resources, security; log coverage + gaps. |
| **Research (×1)** | Check existing code first, then **deep research** (primary sources, papers, upstream docs, peer implementations); links, tradeoffs, experiment. Label `research`. |

- Capacity-aware; never fake active agents. Run rounds alongside fixes.
- **Never stop early:** don't stop after one pass, a quiet round, or busy fix queue. Unreviewed scope ≠ clean round. Stop only at explicit target (full scoped coverage) or **“Stop audits”** / **“Stop all work”**, then shift to fixes/review/CI.

## 3. Fix, review & release
- While auditing: **1 worker + 1 independent reviewer** (`report-only`: no edits). No self-review; scale after audits finish.
- Optimizations: before/after same workload; revert if unsupported.
- Release only with explicit authorization, refreshed refs, and verified exact SHAs.

## 4. Report & resume
- **Report (`report.md`):** append per round, dedup by root cause, keep stable IDs. Separate `research`/`confirmed`; keep `rejected`/`deferred`/`blocked`/`unverified` with reasons.
  - Fields: `id`, `type`, `severity`, `confidence`, `baseline_sha`, `file:line`, `impact`, `evidence`, `fix`, `owner`, `status`, `patch_sha`, `verdict`, `verification`.
- **Handoff & resume (`state.json`):** pass IDs/paths/SHAs/verdicts only. Save `goal`, `target`, `baseline`, `round`, `coverage`, `assignments`, `pending_reviews`, `blocked_checks`, `next_action`. Reconcile with branches/commits/CI on resume; never repeat accepted rounds or restart stopped audits.
