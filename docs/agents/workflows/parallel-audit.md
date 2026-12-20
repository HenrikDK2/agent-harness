# Parallel Audit & Optimization

Lazy-loaded, resumable workflow; never auto-start. Skip intro if requested.

## Contract
| Item | Rule |
| --- | --- |
| **Target & goal** | Ask for measurable target if unset (e.g., N clean rounds). Duplicates, rejects, unmeasured research never count. Use host goal tool, else `state.json`. |
| **Modes** | Default: full repo, `audit+research+fix+verify`. Support `report-only`. Release needs **explicit authorization**. |
| **Controls** | **“Stop audits”:** end discovery/research; keep fixing. **“Report only”:** no edits. **“Stop all work”:** stop safely. |
| **Shared state** | `<common-root>/target/agent/parallel-audit/{state.json,report.md}` (gitignored, git common dir). Lead owns `report.md` (or 1 writer if read-only). |

## 1. Baseline
- Record baseline SHA; compare checkout/diff base; preserve unrelated work.
- Report `worktree`, `branch`, `baseline`; verify ancestry/diff centrally.

## 2. Discovery & research (parallel)
| Track | Rule |
| --- | --- |
| **Auditors (×2)** | Full scope, separate plans/findings. **Deep pass:** callers, state, edge cases, failure paths (bugs, reliability, perf, resources, security); log coverage + gaps. |
| **Research (×1)** | Check existing code first, then **deep research** (primary sources, papers, docs, peers); links, tradeoffs, experiment. Label `research`. |

- Capacity-aware; never fake active agents. Run alongside fixes.
- **Never stop early:** don’t stop on one pass, quiet round, or busy queue; unreviewed scope ≠ clean round. Stop only at target (full coverage) or **“Stop audits”**/**“Stop all work”**, then shift to fixes/review/CI.

## 3. Fix, review & release
- While auditing: **1 worker + 1 independent reviewer** (`report-only`: no edits). No self-review; scale after audits finish.
- Optimizations: before/after same workload; revert if unsupported.
- Release only with explicit authorization, refreshed refs, exact SHAs.

## 4. Report & resume
- **`report.md`:** append/round, dedup by root cause, stable IDs. Separate `research`/`confirmed`; keep `rejected`/`deferred`/`blocked`/`unverified` with reasons.
  - Fields: `id`, `type`, `severity`, `confidence`, `baseline_sha`, `file:line`, `impact`, `evidence`, `fix`, `owner`, `status`, `patch_sha`, `verdict`, `verification`.
- **`state.json`:** pass IDs/paths/SHAs/verdicts only. Save `goal`, `target`, `baseline`, `round`, `coverage`, `assignments`, `pending_reviews`, `blocked_checks`, `next_action`. Reconcile with branches/commits/CI on resume; never repeat accepted rounds or restart stopped audits.
