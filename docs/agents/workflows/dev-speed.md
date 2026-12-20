# Dev Loop Speed

Lazy-loaded, resumable workflow; never auto-start. Skip intro if requested.

## Contract
| Item | Rule |
| --- | --- |
| **Goal** | Before starting, **ask how many rounds** (default: **unlimited**). Measured rounds across CI, tests, compile, tools, checks/lint until a full pass finds no safe speedup above noise. |
| **Modes** | Default: **`optimize+verify`** (autonomous; honor protected-path approvals). Support **`report-only`**. |
| **Invariants** | **Zero outcome change.** Dev/test/check profiles may trade runtime opt level for compile speed **only** when isolated from release; **release stays fully optimized**. Revert regressions, changed verdicts, or altered release flags/output. |
| **Controls** | **“Stop audits”:** end discovery; finish fixes. **“Report only”:** no edits. **“Stop all work”:** stop safely. |
| **State** | `<common-root>/target/agent/dev-speed/{state.json,report.md}` (gitignored). Lead owns `report.md`. |

## 1. Baseline timing (warm runner, cold + warm)
Pin `worktree`, `branch`, `baseline` SHA; match HW/toolchain/env. Record wall time + slowest items:
- **CI:** jobs, cache hits, serial steps, redundant runs, path filters.
- **Tests:** slowest suites/tests, serial runners, heavy fixtures, compile-per-binary.
- **Compile:** full vs. incremental, linker, dep/codegen/proc-macro hotspots, rebuild triggers, cache hits.
- **Tools:** wrappers, task runners, codegen, subprocess churn, cold starts.
- **Checks/lint:** clippy/lint/typecheck/format, duplicate scans, missing diff-scope/cache, serial gates.

## 2. Discovery & research (token-friendly)
- **Round 1 only:** 1 read-only Band 3 `#xhigh` online research pass (primary docs, toolchain guides, peer practices; no project names/internal paths) targeting top bottlenecks. Re-run only for a new layer.
- **Targeted audit:** read only flagged configs/scripts/slowest items (`bin/peek`/`rg`; no blind whole-repo reads). Rank by `seconds_saved / risk`.

## 3. Fix, equivalence gate & lock-in
- No workers until **round 1 discovery + ranking finishes** and wins are batched. 1 worker + 1 independent reviewer/round (warm runner cold+warm A/B, same HW/workload).
- **Equivalence proof:** identical test/lint/CI verdicts **and** unchanged release profile/flags/output. Never weaken checks, skip tests, or raise limits.
- Lock in wins (timing budget/guard test); revert noisy or regressing edits.

## 4. Report & resume
- **`report.md`:** `id`, `layer` (`ci`|`tests`|`compile`|`tools`|`checks`), `cold_base`/`cold_new`, `warm_base`/`warm_new`, `release_unchanged`, `verdict_parity`, `file:line`, `status`, `patch_sha`, `verdict`.
- **`state.json`:** `goal`, `mode`, `baseline`, `round`, `layer_coverage`, `pending_reviews`, `next_action`.
