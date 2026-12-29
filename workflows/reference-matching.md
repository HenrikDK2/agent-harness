# Reference Matching

User-triggered, resumable workflow. Follow [reference parity](../checklists/reference-parity.md).

## Goal

Develop one general-purpose tool that matches every reference 1:1 with increasingly little effort. Targets test the tool; they are not the product.

## 1. Plan

Read project instructions. Inspect existing capabilities, references and missing functionality.

Establish the tool, desired output, ordered targets, comparison criteria, diagnostic ruler (fast probe vs. full capture), effort budgets (typed values, lines, edit rounds, rebuild time), protected files, work branch, supporting tracks and report interval (default 30 minutes).

Choose [worker concurrency](../rules/planning.md) within user limits. Record responsibilities, ownership, dependencies and capacity for verification and speed tests.

## 2. Persistent goal

Before dispatch, create a project-specific persistent `/goal` containing:
- Objective and completion criteria.
- Reference paths, order, grouped views and special requirements.
- Worker responsibilities, temporary agents and any user limits.
- Tool design, speed metrics, verification and reporting.
- Protected files, authorized branches and project-specific limits.

Link this workflow instead of repeating its rules. Explicit user requirements override workflow defaults.

If persistent goals are unavailable, provide the full goal prompt and retain it in resumable state.

Re-read the goal after compaction, replacement or resume. Append new targets as requested. Never silently change the objective, worker limit or acceptance criteria. Keep the goal active until completion is proven.

Keep state and evidence gitignored, outside build outputs.

## 3. Dispatch

Lead coordinates; never implements or builds.

Match targets sequentially. Multiple views of one subject form one target; every required view must pass.

Assign each worker a cohesive missing ability or authoring bottleneck rather than isolated micro-patches. Agree on shared interfaces, names and measurements first. Reuse owners, consolidate overlapping primitives and isolate paths and resources. Keep supporting tracks separate.

Investigate stalls immediately. Before replacing an owner, require a pushed handover: completed work, next action, failed attempts, traps and commands.

Workers report to lead; reviewers and runners remain independent.

## 4. Tool and worker loop

- **Extend before creating.** Reuse existing primitives, commands, APIs and components. Never add concepts solely for one target or object category. One ergonomic rule beats three new flags; fold or remove overlapping concepts.
- **Derive over typing.** Prefer plain names, optional settings, inferred defaults and relational constraints (align, ground, mirror, ratios, tokens) over raw coordinates or magic numbers. Lead reviews new terminology and interfaces before widespread adoption.
- **Keep a concise canonical cookbook** (short copy-paste patterns for core abilities) so fresh workers discover existing features instead of reinventing them.
- **Instrument first.** References are rulers: measure, never copy their contents into the output. Maintain one fast command producing side-by-side views, enlarged worst-gap crops, overlays/diffs (silhouette, edges, depth/normals or color/luminance where applicable) and numeric measurements. Use **fast localized probes** (seconds: low-res, crop or sub-part) for iteration; reserve **full multi-view parity captures** for checkpoints, integration and acceptance.
- **Lock stages coarse-to-fine:** (1) proportions, silhouette and placement, (2) primary forms, hierarchy and joins, (3) lighting, material response and contrast, (4) micro-detail and finish. Never polish stage N+1 while stage N fails.

Each worker repeats:

1. Measure and probe the target with the fast ruler (measure → compute → set rule, never nudge → rebuild → squint). Pin settings, references and SHA.
2. Identify the largest failing stage gap or authoring bottleneck. **Two failed tuning attempts, excessive typed values or lines for one part, or a slow inner rebuild** mean a tool, default, constraint or diagnostic capability is missing.
3. Extend the nearest existing feature; use it in a few plain lines with derived values. No arbitrary numerical tuning, point-by-point repairs or target-specific tricks.
4. **Delete and regenerate** the affected part from zero with the improved tool (no carried-over manual tweaks). Prove the capability on two unlike cases made from scratch, including other views and one cheap **perturbation** (shift light, angle, scale or seed) so brittle hacks fail immediately.
5. Re-run the fast probe. Keep stage N clean before moving to stage N+1.
6. Checkpoint: SHA, capability added, concepts removed/merged, three worst gaps, workarounds, checks, omissions and before/after counts of **first-pass fidelity**, typed values, lines, edit rounds, rebuild time and elapsed minutes.

Reject output changes that neither demonstrate a new ability nor reduce clean-sheet creation effort for equivalent fidelity.

## 5. Speed test

After every three new abilities, whenever polish time exceeds twice draft time, and before target acceptance, a fresh worker with only the tool and canonical docs/cookbook recreates a clean slice (or full target) from an unseen reference within a fixed time (default 30 minutes).

Split the run into:
- **Draft pass:** clean-sheet output **before any tuning** → measure **first-pass fidelity**, typed values, lines and time.
- **Polish pass:** edit rounds and minutes spent closing remaining gaps.

Stay within user limits and compare on comparable workloads. If a fresh worker misses an existing feature and reinvents it, fix naming, defaults or docs—do not blame the worker.

If improvement stalls, fix the largest measured bottleneck first, including the creation model, defaults, diagnostics, generation, builds or verification.

Keep results outside final output. Archive temporary agents after preserving evidence.

## 6. Integration and review

- Integrate improvements in an isolated worktree before [batch review](../roles/lead.md#review--integrate). Separate tool and output diffs, track tool surface growth (new vs. merged/removed concepts), require clean-sheet rebuild evidence for authoring improvements and reject output-only tuning and shortcuts.
- Runner gates immutable snapshots. Push only passing SHAs to the authorized work branch. Name baseline failures; never hide regressions.
- Workers continue independent work during checks.
- Lead compares the integrated result independently, whole, enlarged and from every required view.
- Send exact remaining gaps to owners, worst first, only when their work changes. Escalate structural gaps instead of repeating tuning.

Intermediate acceptance does not close a target.

## 7. Acceptance and regression

Fix comparison sizes, views and enlargement beforehand.

A target matches only when:
- A fresh reviewer, unaware of the changes, and lead independently find no visible differences in any required view.
- At least one cheap perturbation (light, angle, scale or seed) holds up without brittle collapse.
- Full parity gate and required checks pass.
- No unresolved workaround remains.
- First-pass fidelity, edit rounds, typed values, lines and time improve or stay no worse than at the previous target on comparable workloads.

Close enough is not a match.

Show evidence and advance without waiting. Reopen on user feedback. Retest matched targets after tool changes; fix regressions before new work. Never overwrite saved references or comparison evidence without approval.

## 8. Reporting and limits

At the requested interval, show target/result (whole and enlarged), three worst gaps, new capabilities (and merged/removed concepts), speed metrics (including first-pass fidelity and edit rounds) and workarounds. Check everything yourself first.

No praise or filler. Otherwise contact the user only for necessary decisions. This cadence overrides Quiet.

Never weaken checks or touch protected files. Commit no plans, logs, research or temporary briefs. Docs describe current behavior.

No agents beyond the approved allocation. No push to main without explicit approval.

Done only when every target matches and all pass again using the final tool.
