# Token and quality rules

Group before routing; [batch verification](escalation-and-gating.md#wave-gating--fixes).

## 1. Bands
Role sets instructions; band sets model and effort. When >1 provider or model family is enabled ([T3 Code](../providers/t3code.md) or multi-family `/swarm`), alternate providers between implementer and reviewer (and away from the lead when practical) so no single family both writes and reviews a diff; otherwise stay on the lead's provider unless asked.

Start at the lowest band expected to pass first try (bands 1–5 need no prior failure). In doubt, go higher if a mistake stays hidden, else lower:
- **1 (trivial):** lookups, inventories, checks, formatting, clean merges.
- **2 (easy, check-verified):** renames, splits, migrations, lint/docs batches, small tested fixes.
- **3 (normal):** features, known-symptom bugs, refactors, reviews, claim disproof.
- **4 (hard / hidden-risk):** `ambiguous`, `sprawling`, `security`, `persistence`, `concurrency`, `crafted-input`, `perceptual-ref`, [`sota-audit`](../checklists/sota-audit.md) (`#xhigh`).
- **5 (extreme, band 4 likely fails):** multiple band 4 risks; lock-free/numeric/protocol/recovery code tests cannot prove; coupled subsystem redesigns.
- **6 (escalated):** band 5 failed and reviewer proved why (`band: 6 (failed-5)`).

Rules:
- **Risk beats cost:** any band 4 tag requires band 4+ (**security always runs at high**). File count sets batching, never band.
- **Escalate +1 band** only on judgment failure. First clear reject: same owner. Unclear brief: fix the brief.
- **Review by diff risk** with a fresh cross-provider reviewer when >1 provider is enabled (e.g. OpenAI ↔ Claude/Gemini). Only review edits (never review read-only lookups, scouts, or doc reads). Docs/format/lint batches: one band 2 reviewer per wave. [Reference reviews](../checklists/reference-parity.md): band 3+.
- Follow-ups, merges, and lint drop back to their own band.

## 2. State & cache
- Track active branches, owned paths, dependencies, and exclusive resources in the lead plan.
- Static prompts first; no dates or hashes in system prompts.
