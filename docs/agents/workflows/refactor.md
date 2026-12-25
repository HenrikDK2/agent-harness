# Refactor

User-triggered, lazy-loaded and resumable. Never auto-start.

## Contract

- Follow [code rules](../checklists/code.md) throughout discovery, implementation and review. Lead, workers and reviewers must read them.
- Ask scope and rounds (default: whole repository, unlimited).
- Default `refactor+verify`; also `report-only`. Confirm breaking changes and protected paths.
- Preserve intended behavior, contracts, data compatibility, visual fidelity, performance and unique regression protection.
- “Stop audits”: finish fixes. “Report only”: no edits. “Stop all work”: stop safely.
- Keep state and evidence gitignored, outside build outputs.

## 1. Baseline and planning

Pin branch, worktree and baseline SHA. Preserve unrelated work. Record existing failures, behavior, performance, test count, build times and iteration costs.

Use deterministic tools and existing documentation to map modules, dependencies, interfaces, configuration, tests, docs and shared ownership.

Recommend the worker count and present the split:

| Worker | Responsibility | Ownership | Dependencies |
| --- | --- | --- | --- |

Explain the trade-off between throughput, quality, token usage and contention. Include reviewer and runner capacity.

Ask how many workers the user wants. Wait for approval before dispatch. No fixed or default worker count. Skip questions already answered.

## 2. Persistent goal

Before dispatch, create a project-specific persistent `/goal` containing:
- Scope, rounds, mode and completion criteria.
- Refactor priorities and project-specific requirements.
- Approved workers, responsibilities and resource allocation.
- Code-rule compliance, preservation requirements, verification and measurable objectives.
- Protected files, authorized branches and reporting.

Link this workflow and the code rules instead of duplicating them. Explicit user requirements override workflow defaults.

If persistent goals are unavailable, provide the full goal prompt and retain it in resumable state.

Re-read the goal after compaction, replacement or resume. Never silently change scope, worker limits or acceptance criteria.

## 3. Discovery

Audit independent areas in parallel. Deeply trace callers, dependencies, state and boundaries. Identify:

- Violations of the code rules, including unclear APIs, naming, values and unnecessary code.
- Duplicate implementations, tools, APIs and sources of truth.
- Coupling, circular dependencies, poor cohesion and misplaced responsibilities.
- Unnecessary abstractions, wrappers, interfaces and dependencies.
- Weak typing, invalid states, hidden errors and inconsistent fallbacks.
- Unjustified functional restrictions, artificial limits and policy assumptions.
- Dead code, stale caches, leaks and lifecycle inconsistencies.
- Rebuild fan-out, initialization costs and excessive hot-path work.
- Redundant tests, expensive fixtures and temporary documentation.

Record code-rule violations with exact locations and the relevant rule. Deduplicate by root cause; rank by impact, effort and risk. Avoid cosmetic or speculative rewrites.

Begin ready independent batches once discovery and shared contracts are settled; audit remaining areas concurrently. Reuse valid evidence and never repeat unchanged discovery.

## 4. Dispatch

Lead coordinates; never implements or builds. Follow [planning](../rules/planning.md).

- Group related findings. Use the fewest suitable workers within the approved allocation. Reuse owners; reserve disjoint write paths and resources.
- Brief each batch with root cause, canonical owner, affected consumers, applicable code rules, invariants, expected gain and acceptance proof.
- Resolve foundational dependencies first. Integrate shared glue once.
- Establish missing behavioral coverage before risky changes. Separate mechanical moves from behavioral fixes.
- Investigate stalls immediately. Before replacing an owner, preserve completed work, next action, failed attempts, traps and commands.
- Workers report to lead; reviewers and runners remain independent.
- Decide routine reversible choices autonomously. Escalate only consequential decisions or genuine blockers. Ask before increasing worker capacity.

## 5. Refactor

- **Extend before creating.** Reuse canonical functionality, migrate consumers and remove superseded paths while preserving required compatibility.
- Apply the code rules to every changed API, interface, module and implementation. Simplify the API rather than documenting unnecessary complexity.
- Prefer cohesive, independently testable modules and explicit state/resource ownership.
- Separate stable shared contracts from frequently changing implementation. Keep dependencies shallow; split by responsibility and rebuild cost, not arbitrary line counts.
- Maintain one source per contract. Remove unused code, exports, dependencies, configuration and assets. Reduce dependency weight and unnecessary feature activation.
- Verify indirect consumers, supported platforms, profiles and feature combinations.
- Remove unjustified project-specific functional restrictions and arbitrary limits; preserve legitimate safeguards.
- Preserve serialization compatibility and determinism where required.
- Enforce recurring issues through existing compiler, lint and lightweight contract checks. Reject speculative abstractions and complexity displacement.

## 6. Tests and documentation

- Audit tests by behavior, failure mode, effectiveness, cost and maintenance value.
- Delete redundant, obsolete and ineffective tests. Consolidate equivalent cases, fixtures and compatible test binaries. Prefer compile-time guarantees and cheaper equivalent protection.
- Preserve unique regression, contract, failure-path, boundary, security and concurrency coverage. Never delete tests merely because they fail or are slow.
- Identify surviving protection for every removal. Use targeted mutation testing when uncertain. Independently review removals and measure suite size, binaries, build and execution time.
- Delete temporary research, reports, completed plans, obsolete roadmaps, handoffs, summaries, benchmark dumps and scratch files.
- Remove stale and duplicate docs. Preserve open work and lasting decisions in canonical pages; repair links and indexes per [doc-audit](../rules/doc-audit.md).
- Keep future temporary material outside tracked files.

## 7. Pipelined verification

- Follow [checks](../rules/checks.md). Run the smallest relevant proof after each batch, not each edit. Reuse valid unchanged evidence.
- Independent reviewers audit immutable SHAs against the code rules, migrated consumers, removals, architectural boundaries and equivalence while workers continue independent work.
- Reject new code-rule violations, regressions, missing evidence, unsupported gains and incomplete migrations.
- Return fixes to the same owner where appropriate; avoid restarting discovery or spawning replacements unnecessarily.
- Measure claimed gains on matched workloads. Isolate cold builds from live state.
- Batch accepted changes into warm integration gates before authorized pushes. Never weaken checks or hide failures.

## 8. Reporting and resume

Report verified improvements, remaining findings, removed code/docs/tests, before/after metrics, blockers and SHAs. Preserve deferred and rejected findings with reasons.

Reconcile goal, state and Git on resume. Never repeat accepted work.

Monitor accepted throughput, rework, iteration time and resource contention. Adjust assignments within the approved allocation; prioritize the largest measured bottleneck.

Finish at the requested rounds or when full coverage reveals no justified refactor remaining. Complete pending verification before declaring done and clearing the goal. Never invent work to fill another round.
