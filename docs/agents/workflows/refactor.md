# Refactor

Lazy-loaded, resumable workflow; never auto-start. Skip intro if requested.

## Contract
- Ask scope and rounds (default: whole repository, unlimited).
- Default `refactor+verify`; also `report-only`. Confirm breaking changes and protected paths.
- Preserve intended behavior, public contracts, data compatibility, visual fidelity and performance. Never reduce unique regression protection or weaken verification gates.
- “Stop audits”: finish fixes. “Report only”: no edits. “Stop all work”: stop safely.
- Keep state and evidence gitignored, outside build outputs.

## 1. Baseline
Pin branch, worktree and baseline SHA. Record existing failures, behavior, runtime performance, test count, build times and iteration costs. Preserve unrelated work.

## 2. Discovery
Map the entire stack. Deeply trace callers, dependencies, state and boundaries. Identify:
- Duplicate implementations, tools, APIs and sources of truth.
- Poor cohesion, coupling, circular dependencies and misplaced responsibilities.
- Oversized modules, unnecessary abstractions and redundant wrappers.
- Weak typing, invalid states, inconsistent errors and hidden fallbacks.
- Unnecessary functional restrictions, artificial limits and hardcoded policy assumptions.
- Dead code, unused dependencies, exports, configuration and assets.
- Resource leaks, stale caches and inconsistent lifecycle handling.
- Excessive rebuild fan-out, initialization costs and hot-path work.
- Redundant tests, expensive fixtures and temporary documentation.

Deduplicate by root cause; rank by impact and risk. Complete initial discovery before implementation.

## 3. Execution rules
- Brief each batch with the root cause, canonical owner, affected consumers, invariants, expected improvement and acceptance proof.
- Follow [planning](../rules/planning.md). Use the fewest suitable workers within the harness cap. Reuse owners for related batches; reserve disjoint paths and resources. Integrate shared glue once.
- Establish missing behavioral coverage before risky changes. Separate mechanical moves from behavioral changes.
- Reject speculative restructuring, complexity displacement and unsupported improvement claims.
- Make routine reversible decisions autonomously. Escalate only consequential changes or genuine blockers.

## 4. Refactor
- **Extend before creating.** Reuse canonical tools, APIs, components and shared functionality.
- Complete migrations end-to-end. Remove superseded paths rather than retaining parallel implementations; preserve required compatibility.
- Keep components cohesive, strongly typed and independently testable. Make invalid states unrepresentable where practical.
- Establish explicit state and resource ownership; eliminate stale caches, leaks and inconsistent lifecycle handling.
- Simplify public interfaces, configuration, defaults, units and error handling. Maintain one canonical source for each contract.
- Separate stable shared contracts from frequently changing implementation. Prefer shallow dependency graphs and focused modules.
- Split by responsibility and rebuild cost, never arbitrary line counts. Eliminate unnecessary indirection without duplicating functionality.
- Remove unused code, exports, dependencies, configuration and assets after verifying direct and indirect consumers.
- Reduce dependency weight and unnecessary feature activation; verify supported platforms, build profiles and feature combinations before removal.
- Remove unjustified or unapproved project-specific functional restrictions and arbitrary limits; preserve legitimate security, correctness and performance safeguards.
- Preserve serialization compatibility and deterministic behavior where required.
- Enforce recurring architectural rules through existing compiler, lint and lightweight contract checks.
- Avoid unrelated rewrites and abstractions without demonstrated value.

## 5. Test consolidation
- Audit tests by behavior, failure mode, effectiveness, execution time, compilation cost and maintenance value.
- Delete redundant, obsolete and ineffective tests. Consolidate equivalent cases into focused parameterized tests; reuse fixtures and helpers.
- Prefer compile-time guarantees and cheap unit tests over expensive integration tests where equivalent protection is proven.
- Consolidate compatible test binaries to reduce compilation, linking and initialization overhead.
- Preserve unique regression, contract, boundary, failure-path, security and concurrency coverage. Never delete tests merely because they are slow or failing.
- Identify the surviving test or invariant that replaces each removed test's protection. Use targeted mutation testing when equivalence is uncertain.
- Independently review removals. Measure before/after test count, test-code size, compiled binaries, build times and execution time. Preserve full verification gates.

## 6. Documentation cleanup
- Delete temporary research notes, audit reports, completed plans, obsolete roadmaps, handoffs, implementation summaries, benchmark dumps and scratch files.
- Remove stale instructions, superseded designs, duplicate pages and outdated references.
- Preserve open work and lasting decisions in existing canonical documentation before deletion.
- Follow [doc-audit](../rules/doc-audit.md); repair links and indexes. Keep docs accurate, concise and human-readable.
- Keep future temporary agent material outside tracked files.

## 7. Verify
Independent reviewers audit immutable SHAs, migrated consumers, removed code and tests, architectural boundaries and behavioral equivalence. Reject regressions, unjustified abstractions and incomplete migrations.

Prove runtime and iteration gains with matched measurements. Isolate cold builds from live state. Gate integrated waves before push. Handle behavioral fixes separately.

## 8. Report and resume
Record findings, evidence, architectural improvements, removed code/docs/tests, verification, status and SHAs. Preserve deferred and rejected findings with reasons.

Reconcile with Git on resume. Never repeat accepted work. Finish at the requested rounds or when full coverage reveals no justified refactor remaining. Never invent work to fill another round.
