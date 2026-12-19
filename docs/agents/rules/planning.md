# Request planning and grouping

Run before creating branches or choosing agent models.

1. **Inventory work items.** For each item, name the code it reads or changes, behavior affected, and proving check. Reuse paths and symbols already given; look up only what is missing with targeted commands (`bin/peek`, `git diff`). Never spawn a `scout` per item.
2. **Group to avoid repeated work.** Merge items sharing a state machine, design decision, implementation file, or expensive test setup. Never group by crate or priority label alone. Keep each change's tests and docs in its group.
3. **Separate independent groups.** If one group changes an interface another needs, keep both with one owner or finish the interface first. Do not treat groups sharing an exclusive build or test resource as parallel. Check a few paths before dispatch when overlap is unknown.
4. **Add agents only off the longest path.** Start from what one owner can finish. Split an independent group only when parallel work beats briefing, context reload, and integration overhead—and builds, review, or quota are not the bottleneck. Split oversized groups only at boundaries where both halves verify independently.
5. **Pick the model last.** Assign role and `band` (`1`/`2`/`3`) per finished group ([criteria](token-quality.md)): routine docs/config batches go to Band 1 `runner` (bounded below cheap-tier pricing cliffs). **Default code groups to Band 2 `worker`** (bounded, clear spec, ~1–3 files); pick Band 3 `worker-big` only when a trigger applies (multi-module/stateful/ambiguous/security/concurrency/takeover).
