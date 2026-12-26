# Code rules

## Design

- Reuse existing features, state, APIs and flows. Justify parallel paths.
- New/changed APIs (functions, commands, settings, formats, languages, errors) must be clear to domain experts new to the project. Fix unclear APIs, not their documentation. Leave unrelated legacy APIs alone.
- Use full, familiar domain names: `radius`, not `r`. One name per concept. Only universal abbreviations; never `utils`, `helpers`, `misc` or `common`.
- Use named values, explicit units and sensible optional defaults. No positional meaning except coordinates, counting into lists or settings encoded in strings. Express each concept once.
- Reduce code, repetition and required values, not name length or whitespace. Separate steps with blank lines, construct values once in place, return named fields, not tuples, keep success and failure together, avoid needless copies.

## Correctness, performance

- Explain errors plainly: what's wrong, where and what to write instead.
- Distinguish missing, invalid and [untrusted input](hostile-input.md). Check bounds, overflow and `cap+1`. Surface errors, stage changes before committing state and prove rollback. Fix in-scope siblings and caches; flag others.
- Enforce native strict typing (TS `strict`, no `any`; Rust targeted Clippy). Distinct ID/unit types, enums for exclusive states, boundary validation. Justify bypasses. No new violations, weakened checks or legacy rewrites.
- Follow [performance](performance.md) for hot paths, I/O and caches. Preserve `SEC:`/`PERF:` markers, docs and guards unless approved.

## Verification

- List applicable edge cases and expected outcomes; test each: missing, empty, zero, one, limit, limit+1, duplicates, invalid input, partial failure/cancellation, retry, concurrency, restart/reload, legacy data/settings and other platforms.
- Test shared state, pipelines and hot paths together. Regression tests must fail without the fix. Ratchet mechanical fixes with static or contract tests. Size/no-growth ratchets count formatter-invariant tokens/AST, not lines.
- No wall-clock test `sleep`s; use injected clocks, file timestamps or readiness signals.
- Parity/inventory tests collect all missing, extra and mismatched items before asserting. Visual/golden failures print runtime adapter and runtime `git rev-parse --short HEAD`; never compile-time env macros (they invalidate worktree caches).
- New subsystems and hot paths require skeptical pre-implementation design notes (<40 lines): trade-offs, external sources, host invariants (coordinates, packed fields, ownership, budgets) and runtime mechanics (caches, locks, allocations, barriers, complexity).

## Integration

- [SDKs](agent-api.md): read overview and domain card first; expose through facade, update card and Runtime Gotchas, extend `api_card_sync`.
- Same commit: update owning docs and references to changed rules, names and numbers. Follow [doc-audit](../rules/doc-audit.md); escalate protected files to lead.
