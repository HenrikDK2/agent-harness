# Reference Matching

User-triggered, resumable workflow. Follow [reference parity](../checklists/reference-parity.md).

## Goal

Develop one general-purpose tool that matches every reference 1:1 with increasingly little effort. Targets test the tool; they are not the product.

## 1. Plan

Read project instructions. Inspect existing capabilities, references and missing functionality.

Establish the tool, desired output, ordered targets, comparison criteria, protected files, work branch, supporting tracks and report interval (default 30 minutes).

Recommend the worker count and present the split:

| Worker | Responsibility | Ownership | Dependencies |
| --- | --- | --- | --- |

Explain the trade-off between speed, quality, token usage and contention. Include reviewer, runner and temporary speed-test capacity.

Ask how many workers the user wants. Wait for approval before dispatch. No fixed or default worker count.

## 2. Persistent goal

Before dispatch, create a project-specific persistent `/goal` containing:
- Objective and completion criteria.
- Reference paths, order, grouped views and special requirements.
- Approved workers, responsibilities and temporary agents.
- Tool design, speed metrics, verification and reporting.
- Protected files, authorized branches and project-specific limits.

Link this workflow instead of repeating its rules. Explicit user requirements override workflow defaults.

If persistent goals are unavailable, provide the full goal prompt and retain it in resumable state.

Re-read the goal after compaction, replacement or resume. Append new targets as requested. Never silently change the objective, worker limit or acceptance criteria. Keep the goal active until completion is proven.

Keep state and evidence gitignored, outside build outputs.

## 3. Dispatch

Lead coordinates; never implements or builds.

Match targets sequentially. Multiple views of one subject form one target; every required view must pass.

Assign workers missing abilities, not regions of a target. Agree on shared interfaces, names and measurements first. Use the fewest suitable workers within the approved allocation; reuse owners and isolate paths and resources. Keep supporting tracks separate.

Investigate stalls immediately. Before replacing an owner, require a pushed handover: completed work, next action, failed attempts, traps and commands.

Workers report to lead; reviewers and runners remain independent.

## 4. Tool and worker loop

- **Extend before creating.** Reuse existing primitives, commands, APIs and components. Never add concepts solely for one target or object category.
- Use plain names, optional settings, sensible defaults and one expression per concept. Lead reviews new terminology and interfaces before widespread adoption.
- References are rulers: measure, never copy their contents into the output.

Each worker repeats:

1. Generate output beside the target with equivalent views, sizes, lighting and inputs. Pin settings, references and SHA.
2. Identify the largest noticeable difference and the missing tool capability. Two failed tuning attempts mean an ability is missing.
3. Extend the nearest existing feature; use it in a few plain lines. No arbitrary numerical tuning, point-by-point repairs or target-specific tricks.
4. Prove the capability on two unlike cases made from scratch, including other views where available.
5. Compare again. Fix major differences before minor ones.
6. Checkpoint: SHA, capability, three worst gaps, workarounds, checks, omissions and before/after counts of typed values, lines, attempts and minutes.

Reject output changes that neither demonstrate a new ability nor reduce the effort required for equivalent fidelity.

## 5. Speed test

After every three new abilities and before target acceptance, a fresh worker with only the tool and docs recreates part of an unseen reference within a fixed time (default 30 minutes).

Use approved capacity. Measure fidelity, typed values, lines, attempts and elapsed time on comparable workloads. Reduce effort without sacrificing fidelity.

If improvement stalls, fix the largest measured bottleneck first, including tool usability, generation, builds or verification.

Keep results outside final output. Archive temporary agents after preserving evidence.

## 6. Integration and review

- Integrate reviewed improvements in an isolated worktree. Separate tool and output diffs; reject output-only tuning and shortcuts.
- Runner gates immutable snapshots. Push only passing SHAs to the authorized work branch. Name baseline failures; never hide regressions.
- Workers continue independent work during checks.
- Lead compares the integrated result independently, whole, enlarged and from every required view.
- Send exact remaining gaps to owners, worst first, only when their work changes. Escalate structural gaps instead of repeating tuning.

Intermediate acceptance does not close a target.

## 7. Acceptance and regression

Fix comparison sizes, views and enlargement beforehand.

A target matches only when:
- A fresh reviewer, unaware of the changes, and lead independently find no visible differences in any required view.
- Full parity gate and required checks pass.
- No unresolved workaround remains.
- Typed values and time are no worse than at the previous target.

Close enough is not a match.

Show evidence and advance without waiting. Reopen on user feedback. Retest matched targets after tool changes; fix regressions before new work. Never overwrite saved references or comparison evidence without approval.

## 8. Reporting and limits

At the requested interval, show target/result (whole and enlarged), three worst gaps, new capabilities, speed metrics and workarounds. Check everything yourself first.

No praise or filler. Otherwise contact the user only for necessary decisions. This cadence overrides Quiet.

Never weaken checks or touch protected files. Commit no plans, logs, research or temporary briefs. Docs describe current behavior.

No agents beyond the approved allocation. No push to main without explicit approval.

Done only when every target matches and all pass again using the final tool.
