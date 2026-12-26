# Code rules

Core rules for every `worker` and `reviewer`. For public APIs, SDKs, new subsystems, or visual/parity tests, also read [api-design](api-design.md).

## Design

- Reuse existing features, state, APIs, and flows; keep one canonical implementation; avoid needless abstractions or deps; justify parallel paths.
- Keep code readable: blank lines between steps (≤12 consecutive statements), construct once in place, prefer named types over complex tuples/destructuring, avoid chain-breaking shadowing, keep success/failure together, avoid needless copies, eliminate ≥10-line production duplicates.

## Correctness

- Explain errors plainly: what's wrong, where, and what to do instead.
- Distinguish missing, invalid, and [untrusted input](hostile-input.md). Check bounds, overflow, `cap+1`. Surface errors, stage before committing, prove rollback. Fix in-scope siblings/caches; flag others.
- Enforce native strict typing (TS `strict`, no `any`; Rust targeted Clippy). Use distinct ID/unit types, enums for exclusive states, and boundary validation. Reject new violations, growing debt, or unapproved bypasses.
- Follow [performance](performance.md) on hot paths, I/O, and caches; preserve `SEC:`/`PERF:` markers, docs, and guards unless approved.

## Verification & docs

- Test edge cases: missing, empty, zero, one, limit, `limit+1`, duplicates, invalid input, partial failure/cancellation, retry, concurrency, restart/reload, legacy data, other platforms.
- Test shared state, pipelines, and hot paths together. Regression tests must fail pre-fix. Never use wall-clock `sleep`s (inject clocks or readiness signals).
- Update owning docs and changed rules/names/numbers in the same commit ([doc-audit](../rules/doc-audit.md)); escalate protected files to `lead`.
