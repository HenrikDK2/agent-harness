# Token and quality rules

## 1. Bands
Roles set instructions; bands set model and effort. Explicitly select both at dispatch; never inherit mismatched defaults. Prefer a different worker provider where practical.

Choose each subtask's band, not its parent's band. Start at the lowest likely to pass. Ordinary validation, benchmarks, and checks use their own band; keywords alone do not promote them.
- **1 (trivial):** lookups, inventories, checks, formatting, clean merges.
- **2 (easy, check-verified):** renames, splits, migrations, lint/docs batches, small tested fixes.
- **3 (normal):** features, known-symptom bugs, refactors, claim disproof.
- **4 (hard / hidden-risk):** `ambiguous`, `sprawling`, `security`, `persistence`, `concurrency`, `crafted-input`, `perceptual-ref`.
- **5 (extreme, band 4 likely fails):** multiple band 4 risks; lock-free/numeric/protocol/recovery code tests cannot prove; coupled redesigns.
- **6 (escalated):** band 5 failed and reviewer proved why (`band: 6 (failed-5)`).

- Actual band 4 risks require band 4+ (**security always runs at high**). File count sets batching, never band.
- **Escalate +1** only for judgment failure. First clear reject: same owner. Fix unclear briefs.
- Follow-ups, merges, and lint use their own band.

## 2. Reviewer routing

Use the provider's band mapping for reviewer model and effort. Pick the lowest sufficient band for the integrated diff: 2 for routine docs/config, 3 for ordinary changes, 4+ for hidden risk or cumulative multi-round diffs. [Reference reviews](../checklists/reference-parity.md) require 3+.

Reserve a provider outside the author roster or a separate family where available on single-provider hosts. Report `BLOCKED` if required independence or routing is unavailable.

## 3. State & cache
- Track active branches, owned paths, dependencies, and exclusive resources in the lead plan.
- Static prompts first; no dates or hashes in system prompts.
