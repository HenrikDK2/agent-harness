# Token and quality rules

Group before routing; [batch verification](planning.md#verification-and-fixes).

## 1. Bands
The role sets the instructions; the band sets model and effort. Stay on the lead's provider unless the user says otherwise or a multi-provider host ([T3 Code](../providers/t3code.md)) exposes enabled providers.

**The lead judges difficulty before dispatch:** how much must be worked out first, how many things must be right at once, whether a check would catch a mistake, and what a missed one costs. Start at the lowest band you expect to pass the first time; bands 1–5 need no earlier failure. Examples guide, they do not decide. In doubt, go higher if a mistake would stay hidden, else lower.

- **1, nothing to decide:** lookups, inventories, running checks, logs, formatting, clean merges.
- **2, easy (known change, a check catches mistakes):** renames, splits, migrations, lint and docs batches, error propagation, small fixes with a test.
- **3, normal:** features, bugs with a known symptom, refactors, reviews, disproving a claim.
- **4, hard (unknown cause, or mistakes stay hidden):** `ambiguous`, `sprawling` (coupled logic), `security` (memory safety, auth, privilege), `persistence` (data loss), `concurrency` (races, flaky timing), `crafted-input`, `perceptual-ref`, [`sota-audit`](../checklists/sota-audit.md) (`#xhigh`).
- **5, extremely hard (band 4 would likely fail):** several band 4 risks at once; new lock-free, numeric, protocol or recovery code tests cannot prove; redesigning coupled subsystems.
- **6, band 5 failed and the reviewer showed why:** `band: 6 (failed-5)`; the router refuses other uses.

Rules:
- **Risk beats cost:** a band 4 tag means band 4 or higher, so **security work always runs at high**. File count decides batching, never the band.
- **After dispatch, go up one band** only when a check or review fails on judgment. First clear reject: same owner. Unclear brief: fix the brief, not the band.
- **Review by the risk of the diff**, not the author's band, with a fresh reviewer. Only review edits (never spawn a reviewer for read-only lookups, scouts, or doc reads). Docs, format and lint edit batches: one band 2 reviewer per wave. [Reference reviews](../checklists/reference-parity.md): band 3 or higher.
- After a takeover, merges, lint and follow-ups drop back to their own band.

## 2. State
Track active branches, owned paths, dependencies, and exclusive resources explicitly in the lead plan.

## 3. Cache
Static prompts first; no dates or hashes in system prompts.
