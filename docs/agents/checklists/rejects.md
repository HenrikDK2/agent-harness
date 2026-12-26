# Common rejects

Cross-cutting rejects; check every item before `DONE`. Keep <=15 items:
- Domain rejects belong in [hostile-input](hostile-input.md), [performance](performance.md), or your project's domain checklists.
- **Rule of Two:** on the 1st reject of a class, log it in the project's `docs/agents/checklists/rejects.md` (never under `.agent-harness/`); on the 2nd reject of the same class, enforce it via lint, strong type, or test helper (`<quality-gates>`) and delete the text bullet.

## Correctness & state
- Errors hidden behind defaults or ignored results.
- Panic, overwrite or false success on too little input or no convergence.
- One-way-only checks.
- State popped, evicted, or overwritten before a fallible step succeeds.
- Integer halving/scaling turning non-zero size into `0`; test smallest sizes and fractional scales.
- One bad client/item failing the whole batch/frame or silently skipped; isolate and handle it cleanly.
- Fix misses cached copies: search every store (cache, layout, theme, config) and setters.
- Fixing only the named example, not its siblings.
- Unbriefed functional restrictions, capability downgrades/stubs, or hidden side effects ([integrity](integrity.md)).

## Tests & hygiene
- Skipped, ignored, or loosened tests.
- Test still passes with check removed (reused buffer resets need a failed/blocked call before a good one).
- Untested failure path: prove partial-change rollback by injecting the failure.
- Claims without measured numbers (or simulated numbers presented as hardware absolutes).
- Separate check and commit commands: join with `&&` so failures never commit.
- Unapproved edits to protected files, or stale mentions left in the repo.
