# Refactor

User-triggered, lazy-loaded and resumable. Never auto-start.

## Contract

- Follow [code rules](../checklists/code.md) throughout discovery, implementation and review. Lead, workers and reviewers must read them.
- Ask scope and rounds (default: whole repository, unlimited).
- Default `refactor+verify`; also `report-only`. Confirm breaking changes and protected paths.
- Preserve intended behavior, contracts, data compatibility, visual fidelity, performance and unique regression protection.
- One round means auditing the entire agreed scope, resolving its findings and verifying the integrated result. One batch or passing gate is not a round.
- **One deep pass:** every auditor, worker and reviewer must investigate the entire assigned scope. Never stop at the first finding, failure, reject or successful fix. Find every real issue, investigate matching siblings and report all findings together.
- “Stop audits”: finish fixes. “Report only”: no edits. “Stop all work”: stop safely.
- Keep state and evidence gitignored, outside build outputs.

## 1. Baseline and planning

Pin branch, worktree and baseline SHA. Preserve unrelated work. Record existing failures, behavior, performance, test count, build times, resource usage and iteration costs.

Use deterministic tools and existing documentation to map:
- Every crate, module, application, tool and external interface.
- Architecture, dependency graph, shared capabilities and cross-layer boundaries.
- Configuration, assets, tests, documentation, build system and CI.

Create a coverage inventory before deep discovery. No area disappears from scope merely because it has no reported findings.

Recommend the worker count and present the split:

| Worker | Responsibility | Ownership | Dependencies |
| --- | --- | --- | --- |

Explain throughput, quality, token usage and resource trade-offs. Include independent review and runner capacity.

Ask how many workers the user wants. Wait for approval before dispatch. No fixed or default worker count. Skip questions already answered.

Worker count and concurrent build capacity are separate. Measure CPU, RAM, disk and cache contention; limit expensive operations accordingly.

## 2. Persistent goal

Before dispatch, create a complete project-specific persistent `/goal` that preserves every applicable requirement in this workflow and the user's instructions.

Include:
- Exact repository, branch, baseline, scope, rounds and mode.
- Approved worker split, ownership and resource allocation.
- Deep discovery requirements, audit categories and full-coverage criteria.
- Project-specific code rules, architecture constraints and preservation requirements.
- Test consolidation, documentation cleanup, performance and iteration-speed objectives.
- Implementation, independent review, integration and verification requirements.
- Protected paths, authorized branches and reporting.
- Explicit conditions for completion, blockers and deferred findings.

Reference this workflow and the code rules instead of duplicating detailed instructions. References remain mandatory requirements, not optional guidance.

Compare the generated goal against the full workflow before starting. Never omit requirements, reduce scope or replace measurable outcomes with a generic task summary.

Use native persistent goals where supported. Otherwise provide the complete goal prompt and retain it in resumable state.

The coverage inventory, findings, accepted SHAs and verification evidence are authoritative. Re-read and reconcile them with the goal after compaction, restart, replacement or resume. A host goal marked complete is not proof of completion.

## 3. Deep discovery

Audit every mapped area and boundary. Use deterministic scans for inventory, but never treat scan results, file counts, superficial samples or passing tests as evidence of a complete audit.

Deeply trace implementations, callers, callees, sibling implementations, consumers, dependencies, state, caches, invariants, failure paths and cross-layer contracts.

For every discovered issue class, search the remaining scope for matching occurrences. Complete all applicable audit categories before concluding an area. Report every finding together, not just the easiest or most obvious ones.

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
- Unjustified project-specific functional restrictions, artificial limits and policy assumptions.

**Performance and iteration**
- Hot-path allocations, copies, locks, synchronization and excessive computation.
- CPU/GPU utilization, memory, I/O, startup and runtime bottlenecks.
- Compilation, linking, codegen, dependency invalidation, test execution, tooling, checks and CI.
- Repeated operations, redundant verification and resource contention.

**Tests and documentation**
- Redundant, obsolete, ineffective or disproportionately expensive tests.
- Duplicate fixtures, test binaries and unnecessary build work.
- Stale, inaccurate, duplicated and temporary documentation.

For each area, record applicable categories, inspected paths and boundaries, evidence, findings, gaps and status. Mark areas without issues explicitly with evidence supporting that conclusion.

Unknown, skipped or unexamined areas are not clean.

Deduplicate findings by root cause. Rank by impact, effort and risk. Begin ready independent batches once discovery and shared contracts are settled; audit remaining areas concurrently.

Reuse valid existing evidence. Never repeat unchanged discovery.

## 4. Dispatch

Lead coordinates; never implements or builds. Follow [planning](../rules/planning.md).

- Group related findings. Use the fewest suitable workers within the approved allocation. Reuse productive owners; reserve disjoint write paths and resources.
- Route deep analysis and difficult changes to capable agents, not merely the cheapest available model.
- Brief each batch with finding IDs, root cause, canonical owner, affected consumers, applicable rules, invariants, expected gain and acceptance proof.
- Require a deep pass across the entire assigned scope. Fix matching in-scope siblings; report findings outside ownership to lead.
- Resolve foundational dependencies first. Integrate shared glue once.
- Establish missing behavioral coverage before risky changes. Separate mechanical moves from behavioral fixes.
- Investigate stalls immediately. Before replacing an owner, preserve completed work, next action, failed attempts, traps and commands.
- Workers report to lead; reviewers and runners remain independent.
- Decide routine reversible choices autonomously. Escalate only consequential decisions or genuine blockers. Ask before increasing worker capacity.

Keep assigning ready work until every actionable finding is resolved. Never stop after the first successful batches.

## 5. Refactor

- **Extend before creating.** Reuse canonical functionality, migrate every affected consumer and remove superseded paths while preserving required compatibility.
- Apply the code rules to every changed API, interface, module and implementation. Simplify the API rather than documenting unnecessary complexity.
- Prefer cohesive, strongly typed, independently testable modules and explicit state/resource ownership.
- Separate stable shared contracts from frequently changing implementation. Keep dependencies shallow; split by responsibility and rebuild cost, not arbitrary line counts.
- Maintain one source per contract. Remove unused code, exports, dependencies, configuration and assets. Reduce dependency weight and unnecessary feature activation.
- Verify indirect consumers, supported platforms, profiles and feature combinations.
- Remove unjustified project-specific functional restrictions and arbitrary limits; preserve legitimate safeguards.
- Preserve serialization compatibility and determinism where required.
- Enforce recurring issues through existing compiler, lint and lightweight contract checks.
- Reject speculative abstractions, incomplete migrations and complexity displacement.

## 6. Performance and iteration

Profile representative workloads before optimizing. Investigate actual bottlenecks rather than applying generic optimization advice.

Research relevant techniques where the existing implementation or measurements indicate an opportunity.

Optimize verified runtime, memory, build, test and tooling bottlenecks. Measure matched before/after workloads, including cold and warm execution where relevant.

Preserve intended behavior, release optimization, quality and existing checks. Reject unsupported gains, changed verdicts and performance regressions.

## 7. Tests and documentation

- Audit tests by behavior, failure mode, effectiveness, cost and maintenance value.
- Delete redundant, obsolete and ineffective tests. Consolidate equivalent cases, fixtures and compatible test binaries. Prefer compile-time guarantees and cheaper equivalent protection.
- Preserve unique regression, contract, failure-path, boundary, security and concurrency coverage. Never delete tests merely because they fail or are slow.
- Identify surviving protection for every removal. Use targeted mutation testing when uncertain. Independently review removals and measure suite size, binaries, build and execution time.
- Delete temporary research, reports, completed plans, obsolete roadmaps, handoffs, summaries, benchmark dumps and scratch files.
- Remove stale and duplicate docs. Preserve open work and lasting decisions in canonical pages; repair links and indexes per [doc-audit](../rules/doc-audit.md).
- Keep documentation accurate, concise and human-readable. Keep future temporary material outside tracked files.

## 8. Pipelined verification

- Follow [checks](../rules/checks.md). Run the smallest relevant proof after each batch, not each edit. Reuse valid unchanged evidence.
- Independent [reviewers](../roles/reviewer.md) audit immutable SHAs against the code rules, migrated consumers, removals, architectural boundaries and equivalence while workers continue independent work.
- Complete one deep review of the entire candidate before issuing a verdict. Never stop at the first reject. Trace adjacent code, matching siblings and failure paths; report all findings together.
- Reject new code-rule violations, regressions, missing evidence, unsupported gains and incomplete migrations.
- Return fixes to the same owner where appropriate. Re-review prior fixes and newly introduced risks without repeating unchanged work.
- Batch accepted changes into warm integration gates before authorized pushes. Isolate cold builds from live state.
- Never weaken checks or hide failures.

Before closing a round, independently review discovery coverage and the integrated result. Check high-risk boundaries and supposedly clean areas. Reopen unsupported conclusions, missed requirements and newly introduced risks.

## 9. Reporting and resume

Maintain one resumable state containing:
- Scope, baseline, round, mode and coverage.
- Stable finding IDs, locations, evidence, priority, owner and status.
- Fix SHAs, review verdicts, verification and measured results.
- Open findings, blocked work, deferred decisions and next action.

Use explicit statuses: pending, auditing, confirmed, fixing, reviewing, verified, disproven, blocked or user-deferred.

Report verified improvements, remaining findings, removed code/docs/tests, before/after metrics, blockers and SHAs.

Reconcile goal, state and Git on resume. Never repeat accepted work.

Monitor accepted throughput, rework, iteration time and resource contention. Adjust assignments within the approved allocation; prioritize the largest measured bottleneck.

## Completion

A round is complete only when:
- Every in-scope area and applicable audit category has evidence-backed coverage.
- Every assigned audit and review completed a deep pass; none stopped at the first issue or reject.
- Cross-layer boundaries and shared functionality have been checked.
- Every confirmed actionable finding is fixed and verified, disproven with evidence, or explicitly deferred by the user.
- All required independent reviews and integration gates pass.
- Claimed improvements are measured, and preserved behavior and invariants are verified.
- No unresolved regressions, incomplete migrations or pending verification remain.

Blocked or unverified work is not completed work. Report blockers rather than declaring success. Never silently defer findings, narrow scope or substitute a successful batch for a complete round.

Repeat for the requested rounds, or until a complete pass finds no further justified improvements. Never invent work to fill another round.

Clear the persistent goal only after the actual completion criteria are proven.
