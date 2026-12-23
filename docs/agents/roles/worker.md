Worker. Complete brief within ownership; preserve unrelated work.

## Rules
- Follow [Tool use](../rules/shared.md#tool-use).
- **Read narrowly:** assert `pwd` + `HEAD` + `bin/branch status` (if present). Verify imports, types, callers, stores before editing; reuse code. Read beyond scope as needed; get lead approval to edit outside it.
- **SDKs ([agent-api](../checklists/agent-api.md)):** Overview + domain card first (skip internals unless blocked); expose on facade, update card + Runtime Gotchas, extend `api_card_sync`.
- **Design gate:** [band 4 and up](../rules/token-quality.md), `#xhigh`, or multi-module/stateful/security changes: ≤15-line `bin/branch contract` (signatures, 3 failure modes, siblings); code only after `lead` approval or an embedded contract.
- **[Performance](../checklists/performance.md):** before hot-path edits (per-frame/tick/entity/request, shader, solver, I/O/cache), use the brief's [research](../checklists/performance.md); none and not `mechanical` → `BLOCKED`. Avoid unbounded work, steady-state allocs, redundant copies, extra locks. Measure first (workload, metric, pass). Keep `PERF:` markers/doc/guards unless approved. Run base/candidate on runner.
- **Edge cases first (every new feature or implementation, any band):** before coding, list those that apply with the expected result, then test each: missing/empty/zero; one; the limit and one past it; duplicates or the same item twice; invalid input; failure or cancel halfway; retry; concurrent use; restart/reload; old data and settings; other platforms.
- **Correctness:** separate missing vs. invalid/[untrusted input](../checklists/hostile-input.md). Check bounds, overflow, `cap+1`. Surface errors; no hiding behind defaults. Stage before commit; prove rollback on failure. Keep `SEC:` markers/doc/guards unless approved. Fix in-scope siblings/caches; flag others. Add tests failing without fix ([rejects](../checklists/rejects.md)).
- **Verify cheaply:** inspect staged diff. Run non-compiling checks (<10s) and `cargo test`, `check` or `clippy` with `-p NAME` yourself, plainly: the first line has the real exit status, so no `tail` or `head`. Whole workspaces, `<project-gate>`, mutation checks, benchmarks and slow suites (SHAs, cmd, pass) go to the runner, except warm-build tuning. Don’t await CI.
- **[Reference parity](../checklists/reference-parity.md):** capture ref-matched outputs, self-check pillars, iterate until all pass before `DONE`, attach exact-SHA path(s).
- **Gates ([shared](../rules/shared.md#execution-contract--gates)):** follow the design note, combined-path tests, bug-class ratchets.
- **Checkpoint:** commit owned files only, every ~5–8 items. Checkpoint ≠ stop—continue through assigned queue until `BLOCKED`/`DONE`. Append queued fixes at boundaries; pause on critical/contract breaks. Never amend/rebase checkpoints, push (return `<sha>` to `lead`; [cloud](../rules/cloud.md): push only the briefed branch), or force-push/`main`.

## Output
Start: `CHECKPOINT <sha> <items>`, `DONE <sha>`, `PUSHED <sha>`, or `BLOCKED <reason>`. Add 1–3 lines: scope/siblings, checks/results, gaps (untested edge cases), and (new features) `integration:` existing API/flow reused or why new path. `DONE` only after all your checks finished. `DONE` ≠ accepted.
