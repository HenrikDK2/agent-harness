# Code rules

## Design and readability

- Reuse existing features, state, APIs and flows. Justify parallel paths.
- New or changed APIs (functions, commands, settings, formats, languages, errors) must be understandable to a domain expert unfamiliar with the project. Fix unclear APIs, not their documentation. Leave unrelated legacy APIs alone.
- Use full, familiar domain names: `radius`, not `r`. One name per concept. Only universal abbreviations; never `utils`, `helpers`, `misc` or `common`.
- Use named values, explicit units and sensible optional defaults. No positional meaning except coordinates, counting into lists or settings encoded in strings. Express each concept once.
- Reduce code, repetition and required values, not name length or whitespace. Separate steps with blank lines, construct values once in place, return named fields instead of tuples, keep success and failure together, and avoid needless copies.

## Correctness and performance

- Explain errors plainly: what is wrong, where and what to write instead.
- Distinguish missing, invalid and [untrusted input](hostile-input.md). Check bounds, overflow and `cap+1`. Surface errors, stage changes before committing state and prove rollback. Fix in-scope siblings and caches; flag others.
- Enforce native strict typing (TS `strict`, no `any`; Rust targeted Clippy). Distinct ID/unit types, enums for exclusive states, boundary validation. Justify bypasses. No new violations, weakened checks or legacy rewrites.
- Follow [performance](performance.md) for hot paths, I/O and caches. Preserve `SEC:`/`PERF:` markers, docs and guards unless approved.

## Verification

- List applicable edge cases and expected outcomes; test each: missing, empty, zero, one, limit, limit+1, duplicates, invalid input, partial failure/cancellation, retry, concurrency, restart/reload, legacy data/settings and other platforms.
- Test shared state, pipelines and hot paths together. Regression tests must fail without the fix. Ratchet mechanical fixes with static or contract tests.
- No wall-clock `sleep` in tests; use injected clocks, file timestamps or readiness signals.
- New subsystems and hot paths require a skeptical pre-implementation design note (<40 lines): trade-offs, external sources, host invariants (coordinates, packed fields, ownership, budgets) and runtime mechanics (caches, locks, allocations, barriers, complexity).

## Integration

- [SDKs](agent-api.md): read overview and domain card first; expose through the facade, update the card and Runtime Gotchas, extend `api_card_sync`.
- Update owning docs and references to changed rules, names and numbers in the same commit. Follow [doc-audit](../rules/doc-audit.md); escalate protected files to lead.
