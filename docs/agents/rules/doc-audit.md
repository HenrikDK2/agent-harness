# Documentation policy

Apply the [batch review rules](../roles/lead.md#review--integrate). Include `tests/check-harness` (harness repo) or `<project-gate>` (consuming repos) in the final gate. After workflow changes or at milestones, check accuracy, clarity, duplication and missing requirements.

## Writing
- Write plainly for humans: what it does, why it matters, and how to use it.
- Lead with a 1-line summary; use clear headings, tight bullets, and copy-pasteable commands. Prefer bullets over tables when easier to read raw. Cut filler, never clarity.
- Document public behavior, contracts, and non-obvious decisions — not obvious code.
- Keep docs timeless: no benchmark snapshots, model comparisons, approval notes, dates, or attribution.

## Ownership & structure
- One home per rule, threshold, or checklist item; link instead of repeating. Extend existing pages before creating new ones.
- Update owning docs in the same commit as behavior; delete superseded text and fix references.
- Organize under `docs/README.md`, `docs/{architecture,development,guides,reference/<sdk>}/`, and `docs/agents/{rules,roles,checklists,workflows,providers}/`. Group 2+ related docs into a topic subfolder.

## Limits & audit
- Token edits must **never weaken or drop** rules, thresholds, or gates; rule changes need explicit approval.
- Word cap (`tests/check-harness`): fail >400w (workflows uncapped). Split or trim; never cram or over-abbreviate.
- [Rejects](../checklists/rejects.md): ≤15 cross-cutting items; graduate repeated domain items to their checklist or `<quality-gates>`.
- Audit: fix gate failures, hoist repeated rules from `roles/`/`providers/` into `rules/`, verify 400-line/8,000-byte caps match `.opencode/`, and verify edits didn't weaken rules.
