# Token and quality rules

Group before routing; [batch verification](escalation-and-gating.md#wave-gating--fixes).

## 1. Bands
The role sets instructions; the band sets model and effort. Stay on the lead's provider unless the user says otherwise or [T3 Code](../providers/t3code.md) exposes multiple enabled providers.

Start at the lowest band expected to pass first try (bands 1–5 need no earlier failure). In doubt, go higher if a mistake would stay hidden, else lower:
- **1 (trivial):** lookups, inventories, running checks, formatting, clean merges.
- **2 (easy, check-verified):** renames, splits, migrations, lint/docs batches, small tested fixes.
- **3 (normal):** features, known-symptom bugs, refactors, reviews, claim disproof.
- **4 (hard / hidden-risk):** `ambiguous`, `sprawling`, `security`, `persistence`, `concurrency`, `crafted-input`, `perceptual-ref`, [`sota-audit`](../checklists/sota-audit.md) (`#xhigh`).
- **5 (extreme, band 4 likely fails):** multiple band 4 risks at once; lock-free/numeric/protocol/recovery code tests cannot prove; coupled subsystem redesigns.
- **6 (escalated):** band 5 failed and reviewer showed why (`band: 6 (failed-5)`).

Rules:
- **Risk beats cost:** any band 4 tag requires band 4+ (**security always runs at high**). File count decides batching, never band.
- **Escalate +1 band** only when a check/review fails on judgment. First clear reject: same owner. Unclear brief: fix the brief, not the band.
- **Review by diff risk**, not author band, with a fresh reviewer. Only review edits (never spawn a reviewer for read-only lookups, scouts, or doc reads). Docs/format/lint edit batches: one band 2 reviewer per wave. [Reference reviews](../checklists/reference-parity.md): band 3+.
- Follow-ups, merges, and lint drop back to their own band.

## 2. State & cache
- Track active branches, owned paths, dependencies, and exclusive resources in the lead plan.
- Static prompts first; no dates or hashes in system prompts.
