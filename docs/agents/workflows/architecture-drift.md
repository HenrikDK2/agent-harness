# Architecture Drift & Duplication

Lazy-loaded, resumable whole-stack audit; never auto-start. Skip intro if requested.

## Contract
| Item | Rule |
| --- | --- |
| **Goal** | Before starting, **ask how many rounds** (default: **unlimited** until stop). Map all layers/seams, dedup by root cause, emit ranked consolidation plan. Unmapped seams ≠ clean. |
| **Modes** | Default: **`report-only`** (no edits; name canonical owners first). **`fix+verify`**: after user approves IDs (confirm breaking APIs). |
| **Controls** | **“Stop audits”:** finish seam, finalize report. **“Fix approved”:** start fixes. **“Stop all work”:** stop safely. |
| **State** | `<common-root>/target/agent/architecture-drift/{state.json,report.md}` (gitignored). Lead owns `report.md`. |

## 1. Stack map (Band 1, deterministic)
- Record `worktree`, `branch`, `baseline` SHA; preserve unrelated work.
- Run cheap inventory (`git ls-files`, `bin/peek outline`/`find`, `rg`; no blind whole-repo reads): core/domain, facades/SDKs, UI/CLI/API, app/consumers, config/constants/presets, tests/gates.
- Emit compact seam matrix + duplicate-cluster shortlist (repeated names, constants, helpers, bypassed facade imports).

## 2. Seam audits (Band 2, parallel, read-only)
Split along mapped seams (*core ↔ facade*, *facade ↔ UI/CLI/apps*, *config/state/errors/tests*). Read only assigned seam + shortlist; flag:
- **Duplication:** copy-pasted logic, parallel primitives (consumer reimplementing core/facade), duplicate constants/presets/schemas, dead legacy paths.
- **Inconsistent integration:** bypassed facades, mismatched types/contracts/errors across boundaries, features missing from shared state/UI/CLI/presets/tests, divergent sibling patterns.
- Assign **1 canonical owner** (lowest valid layer) with `file:line` evidence across both sides.

## 3. Report & consolidation plan
- **`report.md`:** dedup by root cause, rank by blast radius, group into cohesive batches (1 owner/cluster).
  - Fields: `id`, `kind` (`duplication`|`inconsistent-integration`), `severity`, `confidence`, `canonical_owner`, `locations`, `evidence`, `fix_batch`, `breaking_api`, `status`, `patch_sha`, `verdict`.
- **`state.json`:** `goal`, `mode`, `baseline`, `seam_coverage`, `approved_ids`, `assignments`, `pending_reviews`, `next_action`.

## 4. Approved fixes & ratchet (`fix+verify` only)
- No workers until **round 1 seam audits finish**, dedup, and group into batches. 1 worker/cluster + independent reviewer (existing-feature integration + combined-path tests; reject unexplained parallel paths).
- Ratchet fixed classes with fast static/contract tests (import/layer boundary or facade sync check).
- Verify combined candidate on warm runner; `lead` pushes branches.
