# Dev Loop Speed

Lazy-loaded, resumable workflow; never auto-start. Skip intro if requested.

## Contract
| Item | Rule |
| --- | --- |
| **Goal** | **Ask rounds** first (default: **unlimited**). Run measured rounds across CI, tests, compile, tools, and checks/lint until a full pass finds no safe speedup above noise. |
| **Modes** | Default: **`optimize+verify`** (autonomous; honor protected-path approvals). Also supports **`report-only`**. |
| **Invariants** | **Zero outcome change.** Dev/test/check profiles may trade optimization level for compile speed **only** when isolated from release; **release stays fully optimized**. Revert regressions, changed verdicts, or altered release flags/output. |
| **Controls** | **“Stop audits”:** end discovery, finish fixes. **“Report only”:** no edits. **“Stop all work”:** stop safely. |
| **State** | `<common-root>/target/agent/dev-speed/{state.json,report.md}` (gitignored). Lead owns `report.md`. |

## 1. Baseline timing (warm runner, cold + warm)
Pin `worktree`, `branch`, and `baseline` SHA; match hardware, toolchain, and env. Record wall time and slowest items:
- **CI:** jobs, cache hits, serial steps, redundant runs, path filters.
- **Tests:** slowest suites, serial runners, heavy fixtures, compile-per-binary.
- **Compile:** full vs incremental, linker, dependency/codegen/proc-macro hotspots, rebuild triggers, caches.
- **Tools:** wrappers, task runners, codegen, subprocess churn, cold starts.
- **Checks/lint:** clippy/lint/typecheck/format, duplicate scans, missing diff-scope or cache, serial gates.

## 2. Discovery & research
- **Round 1 only:** 1 read-only Band 3 `#xhigh` online research pass (primary docs, toolchain guides, peer practices; no project names or internal paths) targeting top bottlenecks. Re-run only for a new layer.
- **Targeted audit:** read only flagged configs, scripts, and slowest items (`bin/peek`/`rg`; no blind whole-repo reads). Rank by `seconds_saved / risk`.

## 3. Fix, equivalence & lock-in
- No workers until **round 1 discovery and ranking finish** and wins are batched. Run 1 worker + 1 independent reviewer per round (warm runner, cold + warm A/B, same hardware/workload).
- **Equivalence proof:** identical test, lint, and CI verdicts **and** unchanged release profile, flags, and output. Never weaken checks, skip tests, or raise limits.
- Lock in wins with a timing budget or guard test; revert noisy or regressing edits.

## 4. Report & resume
- **`report.md`:** `id`, `layer` (`ci`|`tests`|`compile`|`tools`|`checks`), `cold_base`/`cold_new`, `warm_base`/`warm_new`, `release_unchanged`, `verdict_parity`, `file:line`, `status`, `patch_sha`, `verdict`.
- **`state.json`:** `goal`, `mode`, `baseline`, `round`, `layer_coverage`, `pending_reviews`, `next_action`.
