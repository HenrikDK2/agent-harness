# Architecture Drift & Duplication

Lazy-loaded, resumable whole-stack audit; never auto-start. Skip intro if requested.

## Contract
- Ask rounds (default: unlimited until stopped). Map every layer and seam; rank consolidation opportunities by root cause. Unmapped ≠ clean.
- Default `report-only`: identify canonical owners and propose fixes. `fix+verify` requires approved IDs; confirm breaking API changes.
- Controls: “Stop audits” finishes the current seam; “Fix approved” starts fixes; “Stop all work” stops safely.
- State: `<common-root>/target/agent/architecture-drift/{state.json,report.md}` (gitignored; preserve before build cleanup). Lead owns reports.

## 1. Inventory (band 1)
Pin worktree, branch and baseline SHA. Preserve unrelated work. Use `git ls-files` and `bin/agent outline`/`find`, not blind repository reads.

Map domain/core, shared libraries, facades/SDKs, UI/CLI/API, consumers, tools, configuration, state, tests and gates. Produce a seam matrix and capability inventory: what exists, who owns it and who consumes it.

## 2. Audit (band 3, parallel, read-only)
Partition independent seams. Investigate callers, implementations and siblings. Identify:
- Duplicate behavior, algorithms, tools, commands, helpers, schemas, constants and legacy paths, even when names differ.
- Bypassed facades, inconsistent contracts, state, errors and incomplete consumer integration.
- Features implemented separately that could extend an existing capability.

Assign one canonical owner at the lowest appropriate layer. Support findings with `file:line` evidence across boundaries.

## 3. Consolidation rules
- **Extend before creating.** Reuse existing tools, APIs, components and primitives. Add a new capability only when existing ones cannot reasonably support it; justify why.
- One implementation per capability. Migrate consumers and remove superseded paths. Avoid redundant wrappers, competing entry points and permanent compatibility layers.
- Keep unrelated responsibilities separate. Don't combine them merely to reduce file or tool count.
- Preserve behavior, strict typing, public contracts and performance. Prefer small, composable modules behind coherent interfaces.

## 4. Report and plan
Deduplicate findings by root cause; rank by impact, maintenance cost and risk. Group related fixes with one owner per cluster.
- Report: ID, kind, severity, confidence, canonical owner, locations, evidence, consolidation plan, breaking API, status, SHA, verdict.
- State: goal, mode, baseline, round, seam coverage, approved IDs, assignments, pending reviews, next action.

## 5. Fix and verify
After round-one coverage and grouping, dispatch approved cohesive batches with disjoint ownership and independent review.
- Review existing-feature reuse, migrated callers and remaining parallel paths. Reject unjustified new tools or abstractions.
- Add fast regression guards for recurring duplication and boundary violations.
- Verify combined behavior, contracts and performance on a warm runner. Lead pushes only verified changes.

Repeat across all seams until stopped or no actionable duplication or drift remains.
