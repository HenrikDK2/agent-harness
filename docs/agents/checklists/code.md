# Code rules

- **Reuse** features, state, APIs and flows; justify parallel paths.
- **APIs** (functions, commands, settings, formats, small languages, errors), new or changed: someone who knows the field, not the project, says what each line does without lookup; else change the API, not docs. Don't rewrite old ones.
- **Names:** whole, common field words (`radius` not `r`, `height` not `h`), one per thing, the full usual one. Domain/format names only; never `utils`/`helpers`/`misc`/`common`. Short only if universal in language/field (`x`, `y`, `z`, units, `id`, `url`).
- **Values:** no meaning from position alone (except `x`, `y`, `z`), no counting into lists, no settings inside strings. Write one thing one way; show units; optional settings get sensible defaults.
- **Errors:** say plainly what is wrong, where, what to write instead.
- **Less code**: fewer things to say, values to type, repeats; never shorter names or crowded lines.
- **Clear steps:** blank line between steps; build a value once, in place; return named fields, not tuples; success and failure side by side; no needless copies.
- **SDKs ([agent-api](agent-api.md)):** overview and domain card first; expose on the facade, update card and Runtime Gotchas, extend `api_card_sync`.
- **Design note** (new subsystem/hot path), <40 lines: tradeoffs, sources for outside facts, host invariants (coords, packed fields, ownership, budgets), runtime mechanics (cache, locks, allocs, barriers, `O(N)`). Skeptic pass first.
- **Edge cases** of new code: list applicable ones, expected results; test each: missing/empty/zero; one; the limit and one past it; duplicates; invalid input; failure or cancel halfway; retry; concurrent use; restart/reload; old data and settings; other platforms.
- **Correctness:** separate missing from invalid/[untrusted input](hostile-input.md). Check bounds, overflow, `cap+1`. Surface errors. Stage before commit; prove rollback. Fix in-scope siblings and caches; flag others.
- Hot paths (per frame or request, I/O, cache): follow [performance](performance.md). Keep `SEC:`/`PERF:` markers, docs and guards unless approved.
- **Tests:** cover shared state, pipelines and hot paths together; add tests failing without the fix; **ratchet** mechanical fixes with a static or contract test.
- **Strict typing:** gate on native strict checks (TS `strict`, no `any`; Rust with targeted Clippy). No new violations, loosening or legacy rewrites. Distinct types for IDs/units; enums for exclusive states; validate external data at boundaries; justify bypasses.
- Same commit: update owning docs and all refs to changed rules, names and numbers; escalate protected files to `lead`. Docs stay token-lean ([doc-audit](../rules/doc-audit.md)). No incremental caches in ephemeral worktrees (`CARGO_INCREMENTAL=0`).
