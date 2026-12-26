# Refactor

User-triggered, lazy-loaded and resumable. Never auto-start.

## Contract

- Follow [code rules](../checklists/code.md), [integrity](../checklists/integrity.md), [planning](../rules/planning.md), [checks](../rules/checks.md) and [doc-audit](../rules/doc-audit.md). All applicable rules remain mandatory.
- Ask scope and finding target (default: whole repository, until clean). Support `refactor+verify` and `report-only`. Confirm breaking changes and protected paths.
- Preserve intended behavior, contracts, data compatibility, visual fidelity, performance and unique regression protection.
- Lead recommends worker allocation and confirms limits. Create a persistent project-specific `/goal` preserving every applicable requirement, restriction and completion condition.
- “Stop audits”: finish fixes. “Report only”: no edits. “Stop all work”: stop safely.
- Keep state, `roadmap.md` and evidence gitignored, outside build outputs.

## 1. Audit

Pin the baseline SHA, branch and worktree. Preserve unrelated work. Record existing failures, behavior, performance, test count, build times, resource usage and iteration costs.

Map the entire scope, including all modules, dependencies, interfaces, shared capabilities, boundaries, configuration, assets, tests, documentation, builds and CI.

Use as many capable auditors as provide useful parallel progress. Group independent areas and avoid duplicating research or contending for resources.

**Deeply audit every assigned area.** Trace callers, callees, sibling implementations, consumers, state, caches, invariants, failure paths and cross-layer contracts. Never stop at the first finding or report only obvious issues. Search the applicable scope for every discovered issue class.

Investigate:

**Code quality**
- Every applicable code rule, including API clarity, naming, values, typing, errors and unnecessary code.
- Invalid states, hidden failures, silent fallbacks and inconsistent lifecycle handling.

**Architecture**
- Duplicate implementations, tools, APIs, algorithms and sources of truth.
- Bypassed facades, inconsistent consumer integration and misplaced responsibilities.
- Coupling, circular dependencies, excessive rebuild fan-out and unnecessary public interfaces.
- Speculative abstractions, redundant wrappers and functionality that should extend existing capabilities.

**Hygiene**
- Dead code, unused crates, exports, dependencies, features, assets and configuration.
- Stale caches, resource leaks and unnecessary initialization.

**Implementation integrity**
Audit against [integrity](../checklists/integrity.md), preserving legitimate security, correctness, and `SEC:`/`PERF:` safeguards:
- Unjustified functional restrictions, artificial limits/caps, arbitrary allowlists/denylists, unrequested rejection paths, unsolicited warnings/disclaimers, and hardcoded policy assumptions.
- Silent capability downgrades, placeholder/no-op stubs, dummy/synthetic production paths, quietly dropped inputs/modes, disabled options, and silent fallbacks that report success while skipping work.
- Hidden side effects: unrequested external/network calls, telemetry/beacons, altered URLs/dependencies, unexpected mutations, subtle logic inversions, and silently weakened validation or test guards.

**Performance and iteration**
- Hot-path allocations, copies, locks, synchronization and excessive computation.
- CPU/GPU utilization, memory, I/O, startup and runtime bottlenecks.
- Compilation, linking, codegen, dependency invalidation, tests, tooling, checks and CI.
- Repeated operations, redundant verification and resource contention.

**Tests and documentation**
- Redundant, obsolete, ineffective or disproportionately expensive tests.
- Duplicate fixtures, test binaries and unnecessary build work.
- Stale, inaccurate, duplicated and temporary documentation.

Record coverage, evidence, findings and unchecked areas in a gitignored `roadmap.md` (in the refactor state directory, outside build outputs). Unknown, skipped and unexamined areas are not clean.

Always add every discovered audit issue and unchecked area to `roadmap.md` immediately; never drop an item silently. Keep `roadmap.md` token-friendly:
- Top summary line: `Counts: open=N in_progress=N fixed=N disproven=N deferred=N unchecked=N` so status is readable in one line.
- One compact table row per root cause: `| ID | Status | Area/Paths | Issue | Proof/SHA |` using short IDs (`R-01`, ...) and statuses (`open`, `in_progress`, `fixed`, `disproven`, `deferred`, `unchecked`).
- No prose narratives, code blocks or pasted logs; cite `path:line`, commit SHAs or `log ID`s.
- Lead owns `roadmap.md` updates (no parallel edits); workers report IDs, SHAs and evidence. Update rows in place instead of rewriting sections.

Repeat independent audit passes, challenge earlier conclusions and deduplicate by root cause in `roadmap.md`. Continue until a complete pass finds no new actionable issues, or the requested finding target is reached. Finish active audits and retain every finding.

No implementation before discovery is complete.

## 2. Group and fix

Group all open `roadmap.md` items by root cause, shared architecture, files, dependencies and rebuild costs. Rank by impact, effort and risk; update item statuses as batches move.

Use as many capable workers as can make genuinely independent progress. Respect ownership, resource limits and dependencies. Reuse productive owners, avoid micro-splitting and integrate shared glue once.

Lead coordinates; never implements or builds. Brief each batch with findings, canonical owner, affected consumers, applicable rules, invariants, expected gain and acceptance proof.

### Refactor rules

- **Extend before creating.** Reuse canonical functionality, migrate every affected consumer and remove superseded paths while preserving required compatibility.
- Apply the code rules to every changed API, interface, module and implementation. Simplify the API rather than documenting unnecessary complexity.
- Prefer cohesive, strongly typed, independently testable modules and explicit state/resource ownership. Make invalid states unrepresentable where practical.
- Separate stable shared contracts from frequently changing implementation. Keep dependencies shallow; split by responsibility and rebuild cost, not arbitrary line counts.
- Simplify interfaces, configuration, defaults, units and errors. Maintain one source per contract.
- Remove unused code, exports, dependencies, configuration and assets. Reduce dependency weight and unnecessary feature activation.
- Verify indirect consumers, supported platforms, profiles and feature combinations.
- Remove unjustified functional restrictions, artificial limits, unsolicited policy gates, placeholder/degraded paths, and unrequested side effects ([integrity](../checklists/integrity.md)); restore full intended behavior with regression coverage while preserving legitimate security, correctness, and `SEC:`/`PERF:` safeguards.
- Preserve serialization compatibility and determinism where required.
- Establish missing behavioral coverage before risky changes. Separate mechanical moves from behavioral fixes.
- Enforce recurring issues through existing compiler, lint and lightweight contract checks.
- Reject speculative abstractions, incomplete migrations and complexity displacement.
- Fix every matching in-scope sibling. Report findings outside ownership to lead.

### Performance and iteration

Profile representative workloads before optimizing. Research relevant techniques where evidence indicates an opportunity.

Optimize verified runtime, memory, build, test and tooling bottlenecks. Measure matched before/after workloads, including cold and warm execution where relevant. Reuse valid baselines.

Preserve intended behavior, release optimization, quality and existing checks. Reject unsupported gains, changed verdicts and performance regressions.

### Tests and documentation

- Audit tests by behavior, failure mode, effectiveness, cost and maintenance value.
- Delete redundant, obsolete and ineffective tests. Consolidate equivalent cases, fixtures and compatible test binaries. Prefer compile-time guarantees and cheaper equivalent protection.
- Preserve unique regression, contract, failure-path, boundary, security and concurrency coverage. Never delete tests merely because they fail or are slow.
- Identify surviving protection for every removal. Use targeted mutation testing when uncertain. Independently review removals and measure suite size, binaries, build and execution time.
- Delete temporary research, reports, completed plans, obsolete roadmaps, handoffs, summaries, benchmark dumps and scratch files.
- Remove stale and duplicate docs. Preserve open work and lasting decisions in canonical pages; repair links and indexes.
- Keep documentation accurate, concise and human-readable. Keep future temporary material outside tracked files.

## 3. Review and verify

- Independent [reviewers](../roles/reviewer.md) deeply audit every immutable candidate against the code rules, migrated consumers, removals, architectural boundaries and equivalence.
- Complete the entire review before issuing a verdict. Never stop at the first reject. Trace adjacent code, matching siblings and failure paths; report all findings together.
- Reject new code-rule or integrity violations, regressions, missing evidence, unsupported gains and incomplete migrations.
- Return fixes to the same owner where appropriate. Re-review prior fixes and new risks without repeating unchanged work.
- Workers continue independent batches during review and verification.
- Run the smallest relevant proof after each batch, not each edit. Reuse valid unchanged evidence.
- Batch accepted changes into warm integration gates before authorized pushes. Isolate cold builds from live state.
- Never weaken checks or hide failures.

## Completion

Continue fixing and reviewing until every `roadmap.md` item is `fixed`, `disproven` with evidence or `deferred` by the user, with zero `open`, `in_progress` or `unchecked` items remaining.

Add newly discovered implementation or review issues to `roadmap.md` immediately. Reinspect affected areas only when changes invalidate previous evidence. Never restart completed repository-wide discovery.

Finish when the agreed scope or finding target is satisfied, all required reviews and gates pass, and no unresolved regressions remain.

Report verified improvements, remaining blockers, before/after metrics and SHAs. Preserve resumable state and clear the persistent goal only when completion is proven.
