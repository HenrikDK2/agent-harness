# Documentation policy

Run `tests/check-harness` (harness repo) or `<project-gate>` (consuming repos) first. Use `runner` + band 2 `reviewer` only for accuracy, clarity, duplication and missing requirements: after workflow changes or at milestones.

## Writing
- Write for humans: say what something does, why it matters and how to use it, in plain, precise language.
- Lead with a 1-line summary; use clear headings, short paragraphs, tight bullets and copy-pasteable code blocks. Prefer bullets to tables when easier to read raw. Cut filler and repetition; don't over-abbreviate.
- Document public behavior, contracts, usage and non-obvious decisions, not obvious implementation.
- Keep docs timeless: no benchmark results (only gains locked in `performance-invariants.md`), model comparisons, stakeholder labels, approval notes, verification dates or attribution.

## Ownership and growth
- One home per rule, threshold, rate or checklist item; link instead of repeating.
- Before adding a page, extend an existing one; never document the same functionality in parallel.
- Change the owning doc in the same commit as the behavior; remove superseded text and update references.
- Keep READMEs minimal and project instructions focused. Load optional workflows and specialist knowledge on demand, never making a mandatory check optional.
- Reject unnecessary growth, not useful information: never trade clarity or completeness for length.
- Enforce mechanically what a check can decide, in the existing gate.

## Structure
Organize by topic with nested subfolders: `docs/README.md` (index), `docs/{architecture,development,guides,reference/<sdk>}/`, `docs/agents/{rules,roles,checklists,workflows,providers}/`. Group 2+ related docs in a topic folder (`docs/development/audio/`, not flat `audio-*.md` files); add a folder `README.md` when large.

## Limits
- Token edits **must not weaken, soften or remove** rules, thresholds or gates; rule changes need explicit approval.
- Word caps (`tests/check-harness`): fail >400, workflows uncapped; split or trim, never cram or abbreviate.
- [Rejects](../checklists/rejects.md): <=15 cross-cutting items; graduate repeated domain items to their domain checklist or `<quality-gates>`.

## Audit
The harness gate checks word caps, links, anchors, reachability, repo paths, `PERF:` references, roles, band tables and number parity; elsewhere confirm links and reachability from `<docs-index>` by hand. Then:
1. Resolve gate failures.
2. Move rules repeated across `roles/` and `providers/` into `rules/`.
3. Confirm compaction ceilings, 400-line / 8,000-byte tool caps and effort defaults match `.opencode/`; commands and features match the code.
4. Check compression diffs for weakened or removed rules.
