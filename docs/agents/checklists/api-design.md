# API, SDK & subsystem design

Read when adding/changing public APIs, SDKs, new subsystems, or visual/golden/parity tests.

## Public APIs & naming

- New/changed APIs (functions, commands, settings, formats, languages, errors) must be clear to outside domain experts. Fix unclear APIs, not docs; leave legacy APIs alone.
- Use full, familiar domain names (`radius`, not `r`), one per concept; universal abbreviations only; never `utils`, `helpers`, `misc`, `common` outside tests.
- Named values, explicit units, sensible defaults, ≤6 args (counting tuple-packed). No positional meaning except coordinates, list-indexing or string-encoded settings. Express each concept once.
- For a [spec-first pause](../rules/planning.md#spec-first-api-review), commit three short, distinct examples and an old→new name table. Review them as an outside user and report `BLOCKED API review <sha>`.

## New subsystems & SDKs

- New subsystems/hot paths need skeptical design notes (<40 lines): trade-offs, sources, host invariants (coordinates, packed fields, ownership, budgets), runtime mechanics (caches, locks, allocations, barriers, complexity).
- [SDKs](agent-api.md): read overview/domain card first; expose via facade, update card + Runtime Gotchas, extend `api_card_sync`.

## Parity & visual tests

- Parity/inventory tests collect all missing/extra/mismatched items before asserting.
- Visual/golden failures print runtime adapter and `git rev-parse --short HEAD`, never compile-time env macros (breaks worktree caches).
