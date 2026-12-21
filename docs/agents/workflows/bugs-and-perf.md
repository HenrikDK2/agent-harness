# Bugs & Performance

Lazy-loaded, resumable workflow; never auto-start. Skip intro if requested.

## Contract
| Item | Rule |
| --- | --- |
| **Goal** | **Ask rounds** (default: **unlimited**); ask target if unset (e.g., N clean). Dupes, rejects, and unmeasured research do not count. Track in host goal or `state.json`. |
| **Modes** | Default: full repo, `audit+research+fix+verify`; also `report-only`. Release needs **explicit approval**. |
| **Controls** | **“Stop audits”:** end discovery, keep fixing. **“Report only”:** no edits. **“Stop all work”:** stop safely. |
| **State** | `<common-root>/target/agent/bugs-and-perf/{state.json,report.md}` (gitignored). Lead owns `report.md` (1 writer if read-only). |

## 1. Baseline
- Record `worktree`, `branch`, `baseline` SHA; verify ancestry/diff; sync behind `.agent-harness/` pins; preserve unrelated work.
- Record `baseline_failures` once ([token-quality](../rules/token-quality.md#4-cheap-verifiers--batch-hygiene)).

## 2. Discovery & research
| Track | Rule |
| --- | --- |
| **Auditors (×2)** | Full scope, separate plans/findings. Deep pass: callers, state, edges, failure paths (bugs, reliability, perf, resources, security); log coverage and gaps. |
| **Research (×1)** | Code first, then [perf research tiers](../checklists/performance.md). Label `research`. |

- **Slots:** `1` sequential (discover → batch-fix → review); `2–3` overlap round 2+ with fix/review; `5+` parallel after round 1. Capacity-aware; never fake agents.
- **Never stop early:** not on 1 pass, quiet round, or busy queue; unreviewed ≠ clean. Stop only at target (full coverage), **“Stop audits”**, or **“Stop all work”**, then finish fixes/review/CI.

## 3. Fix, review & release
- **Gate:** no workers until **round 1 discovery finishes**, deduplicates, and batches (later rounds may overlap).
- **Queue:** `P0` data loss/corruption → `P1` crash/wrong behavior/recovery → `P2` budget/starvation/perf → `P3` minor. Batch lower only when higher is blocked.
- **Batching:** [planning.md](../rules/planning.md) cohesive batches (**High-risk** solo). Require `repro`, `invariants`, `proof` before dispatch.
- **Review:** independent [reviewer](../roles/reviewer.md) (`report-only`: no edits; no self-review; scale post-audit). Optimizations: matched before/after; revert if unsupported. Release: explicit approval, refreshed refs, exact SHAs.

## 4. Report & resume
- **`report.md`:** append/round, dedup by root cause, stable IDs. Separate `research` from `confirmed`; keep `rejected`, `deferred`, `blocked`, `unverified` with reasons.
  - Fields: `id`, `priority`, `type`, `severity`, `confidence`, `baseline_sha`, `file:line`, `impact`, `evidence`, `repro`, `invariants`, `proof`, `fix`, `owner`, `status`, `patch_sha`, `verdict`, `verification`.
- **`state.json`:** `goal`, `target`, `baseline`, `baseline_failures`, `round`, `coverage` (`area->status`), `assignments`, `pending_reviews`, `blocked_checks`, `next_action`. Reconcile with branches, commits, and CI on resume; never repeat accepted rounds or restart stopped audits.
