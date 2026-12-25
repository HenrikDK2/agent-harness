# Refactor

Lazy-loaded, resumable workflow; never auto-start. Skip intro if requested.

## Contract
- Ask scope and rounds (default: whole repository, unlimited).
- Default `refactor+verify`; also `report-only`. Confirm breaking changes and protected paths.
- Preserve intended behavior, contracts, data compatibility, visual fidelity and performance. Never reduce unique regression protection or weaken gates.
- “Stop audits”: finish fixes. “Report only”: no edits. “Stop all work”: stop safely.
- Keep state and evidence gitignored, outside build outputs.

## 1. Baseline and map
Pin branch, worktree and baseline SHA. Record existing failures, relevant behavior, performance, test count, build times and iteration costs.

Use deterministic tools to inventory modules, dependencies, public interfaces, configuration, tests and docs. Map shared ownership and critical boundaries before dispatch. Reuse existing architecture documentation, measurements and evidence; never repeat unchanged discovery.

## 2. Targeted discovery
Audit independent areas in parallel; trace callers, dependencies, state and boundaries. Identify:
- Duplicate implementations, tools, APIs and sources of truth.
- Coupling, circular dependencies, poor cohesion and misplaced responsibilities.
- Unnecessary abstractions, wrappers, public interfaces and dependencies.
- Weak typing, invalid states, hidden errors and inconsistent fallbacks.
- Unjustified functional restrictions, artificial limits and policy assumptions.
- Dead code, stale caches, resource leaks and lifecycle inconsistencies.
- Excessive rebuild fan-out, initialization costs and hot-path work.
- Redundant tests, expensive fixtures and temporary documentation.

Deduplicate by root cause. Prioritize improvements by impact, effort and risk. Begin ready independent batches once their discovery and shared contracts are settled; continue auditing other areas concurrently.

## 3. Dispatch and execution
- Follow [planning](../rules/planning.md). Group related findings, use the fewest suitable workers, reuse owners and reserve disjoint write paths and resources.
- Brief each batch with root cause, canonical owner, affected consumers, invariants, expected gain and acceptance proof.
- Resolve foundational dependencies first. Integrate shared glue once; avoid overlapping discovery and duplicated work.
- Establish missing behavioral coverage before risky changes. Separate mechanical moves from behavioral changes.
- Make routine reversible decisions autonomously. Escalate only consequential changes or genuine blockers.

## 4. Refactor
- **Extend before creating.** Reuse canonical tools, APIs, components and shared functionality.
- Complete migrations end-to-end; remove superseded paths while preserving required compatibility.
- Prefer cohesive, strongly typed, independently testable modules and explicit state/resource ownership. Make invalid states unrepresentable where practical.
- Separate stable shared contracts from frequently changing implementation. Keep dependencies shallow; split by responsibility and rebuild cost, not arbitrary line counts.
- Simplify interfaces, configuration, defaults, units and error handling. Maintain one source per contract.
- Remove unused code, exports, dependencies, configuration and assets. Verify indirect consumers, supported platforms, profiles and feature combinations.
- Remove unjustified project-specific functional restrictions and arbitrary limits; preserve legitimate safeguards.
- Preserve serialization compatibility and determinism where required.
- Enforce recurring issues through existing compiler, lint and lightweight contract checks. Reject speculative abstractions and complexity displacement.

## 5. Tests and documentation
- Audit tests by behavior, failure mode, effectiveness, compilation/execution cost and maintenance value.
- Delete redundant, obsolete and ineffective tests. Consolidate equivalent cases, fixtures and compatible test binaries. Prefer compile-time guarantees and cheaper tests where protection is equivalent.
- Preserve unique regression, contract, failure-path, boundary, security and concurrency coverage. Never delete tests merely because they fail or are slow.
- Identify surviving protection for removals; use targeted mutation testing when uncertain. Independently review removals and measure suite size, binaries, build and execution time.
- Delete temporary research, reports, completed plans, obsolete roadmaps, handoffs, summaries, benchmark dumps and scratch files.
- Remove stale and duplicate docs. Preserve open work and lasting decisions in canonical pages; repair links and indexes per [doc-audit](../rules/doc-audit.md). Keep future temporary material outside tracked files.

## 6. Pipelined verification
- Follow [checks](../rules/checks.md). Run the smallest relevant proof after a batch, not after every edit. Reuse valid unchanged evidence.
- Independent reviewers audit immutable SHAs, migrated consumers, removals, architectural boundaries and equivalence while workers continue independent work.
- Fix rejected changes with the same owner where appropriate. Avoid restarting discovery or spawning replacement workers unnecessarily.
- Measure claimed gains on matched workloads; isolate cold builds from live state. Batch accepted changes into warm integration gates before push.
- Reject regressions, missing evidence, unsupported gains and incomplete migrations. Handle behavioral fixes separately.

## 7. Report and resume
Record coverage, findings, evidence, assignments, removed code/docs/tests, verification, status and SHAs. Preserve deferred and rejected findings with reasons.

Reconcile with Git on resume. Never repeat accepted work. Measure accepted throughput, rework and iteration time; adjust concurrency when contention outweighs progress.

Finish at the requested rounds or when full coverage reveals no justified refactor remaining. Never invent work to fill another round.
