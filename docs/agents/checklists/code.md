# Code rules

## Design

- Reuse existing features, state, APIs, flows; justify parallel paths.
- New/changed APIs (functions, commands, settings, formats, languages, errors) must be clear to outside domain experts. Fix unclear APIs, not their docs. Leave unrelated legacy APIs alone.
- Use full, familiar domain names (`radius`, not `r`), one per concept. Only universal abbreviations; never `utils`, `helpers`, `misc`, `common`.
- Use named values, explicit units, sensible optional defaults. No positional meaning except coordinates, counting into lists or settings encoded in strings. Express each concept once.
- Reduce code, repetition and required values, not name length or whitespace. Blank lines between steps; construct values once in place; return named fields, not tuples; keep success and failure together; avoid needless copies.

## Correctness

- Explain errors plainly: what's wrong, where, the replacement.
- Distinguish missing, invalid, [untrusted input](hostile-input.md). Check bounds, overflow, `cap+1`. Surface errors, stage changes before committing state, prove rollback. Fix in-scope siblings and caches; flag others.
- Enforce native strict typing (TS `strict`, no `any`; Rust targeted Clippy). Distinct ID/unit types, enums for exclusive states, boundary validation. Justify bypasses. No new violations, weakened checks or legacy rewrites.
- Follow [performance](performance.md) for hot paths, I/O, caches. Preserve `SEC:`/`PERF:` markers, docs, guards unless approved.

## Verification

- List applicable edge cases, expected outcomes; test each: missing, empty, zero, one, limit, limit+1, duplicates, invalid input, partial failure/cancellation, retry, concurrency, restart/reload, legacy data/settings, other platforms.
- Test shared state, pipelines, hot paths together. Regression tests must fail pre-fix. Ratchet mechanical fixes with static/contract tests; size/no-growth ratchets count formatter-invariant tokens/AST, not lines.
- No wall-clock test `sleep`s: injected clocks, file timestamps or readiness signals.
- Parity/inventory tests collect all missing, extra, mismatched items before asserting. Visual/golden failures print runtime adapter and runtime `git rev-parse --short HEAD`, never compile-time env macros (they invalidate worktree caches).
- New subsystems/hot paths require skeptical pre-implementation design notes (<40 lines): trade-offs, external sources, host invariants (coordinates, packed fields, ownership, budgets), runtime mechanics (caches, locks, allocations, barriers, complexity).

## Integration

- [SDKs](agent-api.md): read overview, domain card first; expose through facade, update card, Runtime Gotchas, extend `api_card_sync`.
- Same commit: update owning docs and references to changed rules, names, numbers. Follow [doc-audit](../rules/doc-audit.md); escalate protected files to lead.
