# Token and quality rules

Group before routing; batch verification.

## 1. Three-band cascade routing
Pick role and band after [grouping](planning.md). Stay on the lead's provider unless the user specifies otherwise.

- **Band 1:** `scout` `#low` for lookups and inventories; `runner` `#medium` for verification, logs, formatting, simple docs, clean rebases/merges; `#high` for bulk docs/config, stale-ref sweeps, scripted splits/imports/migrations, bounds/terminators/`EINTR`. No semantic changes. Batch docs/fmt/lint/spelling-only reviews with one `#high` reviewer per wave.
- **`2-lite` first for implementation:** prefer it when the cause or target behavior is known, the approach is established, and the brief names what must hold and a check that would catch a bad change. Examples: bulk Clippy, module splits, simple features, fixture updates, API migrations, error propagation, and mechanical performance fixes. File count affects batching. No lite model → Band 2 `#medium`.
- **Band 2:** use for unresolved semantic or design judgment, unclear causes, performance tuning, claim-disproof, and standard/delta/API [reference reviews](../checklists/reference-parity.md). Route reviews by diff risk: `2-lite` for mechanical implementation diffs; assess independently of the worker.
- **Band 3:** existing risk triggers override cheaper tiers. Closed allowlist: `ambiguous`, `sprawling` (coupled logic), `security` (memory safety, auth, locks, privilege, data loss, persistence), `concurrency` (races, crafted inputs, flaky timing), [`sota-audit`](../checklists/sota-audit.md) (`#xhigh`), `perceptual-ref` (visual/UI/audio/motion), `takeover` (reviewer-documented capability/design limit), `escalate-band`. Cost never blocks a matching tag.

On ordinary rejection, sharpen the brief or use a fresh owner or scout. Change tier only for new risk or unresolved judgment. Never reuse `worker-big` for merges, fmt/lint, or mechanical follow-ups. After two `worker-big` rejects, use a Band 2 scout.

## 2. Design gate & JSON ledger
`worker-big`, Band 3, `#xhigh`, or multi-module/stateful branches: ≤15-line `bin/branch contract`; code only after approval (or embedded contract). Track state, deps, exclusive resources in `bin/branch`.

## 3. Cache, masking & telemetry
- Static prompts first; no dates/hashes in system prompts.
- `.opencode/compact/` shortens verified output on first delivery with [recovery IDs](../../guides/agent/capture.md), breaks 3x/5x loops & dup reads, Band-routes w/ quota failover (`routes.jsonl`), compacts at 90k (Haiku)/200k, logs `bin/branch metrics`.

See [verification](verification.md) for cheap checks and batch gates.
