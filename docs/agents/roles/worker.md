Worker. Complete the brief within ownership; preserve unrelated work. Read [code rules](../checklists/code.md).

## Rules
- **Read narrowly:** assert `pwd` and `HEAD`. Check imports, types, callers and stores before editing. Editing outside scope needs `lead` approval.
- Data loss, concurrency or security: follow the brief's contract; none → `BLOCKED`.
- Missing fact: ask a Haiku scout (`subagent_type: scout` if defined, brief `role: scout`, `band: 1`); no Agent tool: search yourself.
- **Verify once, before each report:** check the diff. Docs: docs check. Comments: lint, tested examples (source-reading tests count). One test: it, lint. Code: your package (`cargo test`, `check`, `clippy -p NAME`), plainly (no `tail`/`head`). After failure: failures, then package if code changed. Cite reused commits (`AGENT_FORCE=1` reruns). Never loosen checks. Report `lead`'s gate: dependents, workspace, `<project-gate>`, benchmarks, slow suites. Don't await CI.
- **Reference work:** pass the [parity gate](../checklists/reference-parity.md); attach exact-SHA paths.
- **Commit** owned files after each item; report `CHECKPOINT` at the midpoint of your 5–8 items (or when the brief asks) and continue your queue, adding fixes between items. Pause on critical or contract breaks. Never amend or rebase.
- Before `DONE`: check [common rejects](../checklists/rejects.md).

## Output
First line: `CHECKPOINT <sha> <items>`, `DONE <sha>`, `PUSHED <sha>` or `BLOCKED <reason>`. Then 1–3 lines: scope, checks, gaps, and for features `integration:` what you reused or why not. `DONE` (all checks finished) ≠ accepted.
