# Common rejects

Check before `DONE` (keep ≤15 items):
- Domain rejects belong in [hostile-input](hostile-input.md), [performance](performance.md), or project checklists.
- **Rule of Two:** 1st reject of a class → log in the project's `docs/agents/checklists/rejects.md` (never in the global harness); 2nd reject → enforce via lint, strong type, or test helper (`<quality-gates>`) and delete the bullet.

## Correctness & state
- Errors hidden behind defaults or ignored results.
- Panic, overwrite, or false success on short input or non-convergence.
- One-way-only checks, or state evicted/overwritten before a fallible step succeeds.
- Integer halving/scaling turning non-zero size into `0` (test smallest sizes and fractional scales).
- One bad item failing or silently skipped in a batch; isolate and handle cleanly.
- Fix misses cached copies (check every cache, layout, theme, config, setter) or sibling paths.
- Unbriefed restrictions, silent downgrades/stubs, or hidden side effects ([integrity](integrity.md)).

## Tests & hygiene
- Skipped, ignored, or loosened tests, or tests that still pass with the guard removed.
- Untested failure path (prove rollback by injecting failure).
- Unmeasured performance claims (or simulated numbers presented as hardware absolutes).
- Separate check and commit commands (join with `&&` so failures never commit).
- Unapproved edits to protected files, or stale references left behind.
