# Bugs & Performance

Lazy-loaded, resumable workflow; never auto-start. Skip intro if requested.

## Contract
| Item | Rule |
| --- | --- |
| **Target & goal** | Before starting, **ask how many rounds** (default: **unlimited**). Ask target if unset (e.g., N clean rounds). Dupes/rejects/unmeasured research don’t count. Host goal tool or `state.json`. |
| **Modes** | Default: full repo, `audit+research+fix+verify`. Support `report-only`. Release needs **explicit approval**. |
| **Controls** | **“Stop audits”:** end discovery; keep fixing. **“Report only”:** no edits. **“Stop all work”:** stop safely. |
| **State** | `<common-root>/target/agent/bugs-and-perf/{state.json,report.md}` (gitignored). Lead owns `report.md` (1 writer if read-only). |

## 1. Baseline
- Record `worktree`, `branch`, `baseline` SHA; verify ancestry/diff centrally; preserve unrelated work.

## 2. Discovery & research (parallel)
| Track | Rule |
| --- | --- |
| **Auditors (×2)** | Full scope, separate plans/findings. **Deep pass:** callers, state, edges, failure paths (bugs, reliability, perf, resources, security); log coverage + gaps. |
| **Research (×1)** | Code first, then **deep research** (primary sources, papers, docs, peers); links, tradeoffs, experiment. Label `research`. |

- Capacity-aware; never fake active agents. Run alongside fixes.
- **Never stop early:** not on 1 pass, quiet round, or busy queue; unreviewed scope ≠ clean round. Stop only at target (full coverage) or **“Stop audits”**/**“Stop all work”**, then finish fixes/review/CI.

## 3. Fix, review & release
- While auditing: **1 worker + 1 independent reviewer** (`report-only`: no edits). No self-review; scale post-audit.
- Opts: before/after same workload; revert if unsupported.
- Release: explicit approval, refreshed refs, exact SHAs.

## 4. Report & resume
- **`report.md`:** append/round, dedup by root cause, stable IDs. Separate `research`/`confirmed`; keep `rejected`/`deferred`/`blocked`/`unverified` w/ reasons.
  - Fields: `id`, `type`, `severity`, `confidence`, `baseline_sha`, `file:line`, `impact`, `evidence`, `fix`, `owner`, `status`, `patch_sha`, `verdict`, `verification`.
- **`state.json`:** IDs/paths/SHAs/verdicts only: `goal`, `target`, `baseline`, `round`, `coverage`, `assignments`, `pending_reviews`, `blocked_checks`, `next_action`. Reconcile w/ branches/commits/CI on resume; never repeat accepted rounds or restart stopped audits.
