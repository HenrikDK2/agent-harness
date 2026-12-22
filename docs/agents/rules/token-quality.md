# Token and quality rules

Group before routing; batch verification.

## 1. Bands
One scale for every role: the role sets the instructions, the band sets model and effort. Group first, then pick the lowest band that fits. Stay on the lead's provider unless the user says otherwise.

| Band | Work |
| --- | --- |
| 1 | Nothing to decide: lookups, inventories, running checks, logs, formatting, clean merges |
| 2 | The change is known and a check fails if it is wrong: renames, splits, migrations, lint and docs batches, error propagation, small fixes with a test |
| 3 | Normal code and normal review: features, bugs with a known symptom, refactors, disproving a claim |
| 4 | The cause is unknown, or a mistake would stay hidden: `ambiguous`, `sprawling` (coupled logic), `security` (memory safety, auth, privilege), `persistence` (data loss), `concurrency`, `crafted-input`, `perceptual-ref`, [`sota-audit`](../checklists/sota-audit.md) (`#xhigh`) |
| 5 | Band 4 failed and the reviewer showed why. Only as `band: 5 (failed-4)`; the router refuses any other use |

- **Risk beats cost:** a band 4 tag always applies. File count never raises a band; it decides batching.
- **Go up one band** only after a check or review fails on judgment. A first, clear reject goes back to the same owner. An unclear brief needs a better brief, not a higher band.
- **Review by the risk of the diff**, not by the author's band, with a fresh reviewer. Docs, format and lint batches: one band 2 reviewer per wave. [Reference reviews](../checklists/reference-parity.md): band 3 or higher.
- After a takeover, merges, lint and follow-ups drop back to their own band.

## 2. Design gate & JSON ledger
Band 4 or 5, `#xhigh`, or multi-module/stateful branches: ≤15-line `bin/branch contract`; code only after approval (or embedded contract). Track state, deps, exclusive resources in `bin/branch`.

## 3. Cache, masking & telemetry
- Static prompts first; no dates/hashes in system prompts.
- `.opencode/compact/` shortens verified output on first delivery with [recovery IDs](../../guides/agent/capture.md), breaks 3x/5x loops & dup reads, routes bands with quota failover (`routes.jsonl`), compacts at 90k (Haiku)/200k, logs `bin/branch metrics`.

See [verification](verification.md) for cheap checks and batch gates.
