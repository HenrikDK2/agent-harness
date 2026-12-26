# Code rules

## Design

- Reuse existing features, state, APIs, flows; one canonical implementation; avoid needless abstractions/deps; justify parallel paths.
- New/changed APIs (functions, commands, settings, formats, languages, errors) must be clear to outside domain experts. Fix unclear APIs, not docs; leave legacy APIs alone.
- Use full, familiar domain names (`radius`, not `r`), one per concept; universal abbreviations only; never `utils`, `helpers`, `misc`, `common` outside tests.
- Named values, explicit units, sensible defaults, ≤6 args (counting tuple-packed). No positional meaning except coordinates, list-indexing or string-encoded settings. Express each concept once.
- Reduce code, ≥10-line production duplicates and required values, not names/whitespace. Blank lines between steps (≤12 consecutive statements); construct once in place; named types over complex tuples/destructuring; avoid chain-breaking shadowing; keep success/failure together; avoid needless copies.

## Correctness

- Explain errors plainly: what's wrong, where, the replacement.
- Distinguish missing, invalid, [untrusted input](hostile-input.md). Check bounds, overflow, `cap+1`. Surface errors, stage before committing, prove rollback. Fix in-scope siblings/caches; flag others.
- Enforce native strict typing (TS `strict`, no `any`; Rust targeted Clippy). Distinct ID/unit types, enums for exclusive states, boundary validation. Check new code for readability (skip unchanged moves/generated); track debt vs base; reject new violations, growing debt or unapproved bypasses.
- Follow [performance](performance.md) on hot paths, I/O, caches; preserve `SEC:`/`PERF:` markers, docs, guards unless approved.

## Verification

- Test edge cases: missing, empty, zero, one, limit, limit+1, duplicates, invalid input, partial failure/cancellation, retry, concurrency, restart/reload, legacy data/settings, other platforms. Move tests with owning code.
- Test shared state, pipelines, hot paths together. Regression tests must fail pre-fix. Ratchet mechanical fixes with static/contract tests; size/no-growth ratchets count formatter-invariant tokens/AST, not lines.
- No wall-clock `sleep`s: injected clocks, timestamps or readiness signals.
- Parity/inventory tests collect all missing/extra/mismatched items before asserting. Visual/golden failures print runtime adapter and `git rev-parse --short HEAD`, never compile-time env macros (breaks worktree caches).
- New subsystems/hot paths need skeptical design notes (<40 lines): trade-offs, sources, host invariants (coordinates, packed fields, ownership, budgets), runtime mechanics (caches, locks, allocations, barriers, complexity).

## Integration

- [SDKs](agent-api.md): read overview/domain card first; expose via facade, update card + Runtime Gotchas, extend `api_card_sync`.
- Same commit: update owning docs and changed rules/names/numbers. Follow [doc-audit](../rules/doc-audit.md); escalate protected files to lead.
