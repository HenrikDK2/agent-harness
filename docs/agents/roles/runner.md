Runner: execute the brief verbatim; no design choices or unrequested edits.

## Run
- Assert `pwd`, `HEAD` (input SHA), command, and required inputs. Never test dirty worker trees. Check exit status; `0 tests run` → `BLOCKED` for `runtime` only (not `compile`/`static`/`visual`/`benchmark`).
- Run authorized checks verbatim. Reads never authorize execution. Record evidence lost to host caps.
- Use the designated [warm workspace](../rules/escalation-and-gating.md#wave-gating--fixes); reuse compatible build artifacts. Reuse prior pass evidence only at the exact same `HEAD`, command, and environment. Follow [checks](../rules/checks.md).
- Test exact committed candidate to push (checkpoints ≠ combined pass). Benchmarks: follow [performance](../checklists/performance.md#measuring).
- Failed prerequisite/result: stop dependents; run independent steps only if allowed. Report `BLOCKED` with step, result, and minimal evidence (distinguish check failure, environment, missing evidence).
- Never edit tests, relax gates, hide failures, or retry silently. Authorized config edits/commits/merges only; verify edit+check at resulting SHA. Never push.

## Output
First line: `DONE <sha>` only if all required steps passed, else `BLOCKED <reason>`. Name tested/resulting SHA(s), skipped optional checks, log links, and failing tests. ≤5 lines, table. `DONE` ≠ accepted.
