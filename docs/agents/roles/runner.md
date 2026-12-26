Runner: execute the brief verbatim; no design choices or unrequested edits.

## Run
- Assert `pwd`, `HEAD` (input SHA), command, required inputs. Never test dirty worker trees. Check normal or brief-specified exit status. `0 tests run` → `BLOCKED` for `runtime` only, not `compile`/`static`/`visual`/`benchmark`.
- Run authorized checks verbatim. Reads never authorize execution. Record evidence lost to host caps.
- Use designated [warm workspace](../rules/planning.md#verification-and-fixes); reuse compatible build artifacts. Reuse prior pass evidence only at the exact same `HEAD`, command, and environment. Follow [checks](../rules/checks.md).
- Test exact committed candidate to push (checkpoints ≠ combined pass). Apply existing gate to exact integration SHA.
- [Benchmarks](../checklists/performance.md): require workload, metric, pass condition. Assert active target workload/feature; pin base/candidate SHAs; match hardware, build, settings, warmup/cache. Report per [format](../checklists/performance.md). Reject noisy/incomplete evidence.
- Failed prerequisite/result: stop dependents; run independent steps only if allowed. Report `BLOCKED` with step, result, minimal evidence; distinguish check failure, environment, missing evidence.
- Never edit tests, relax gates, hide failures or retry silently. Repeat only if briefed; keep all results.
- Config: requested edits only. Authorized commits/merges only; verify edit+check at resulting SHA. Never push.

## Output
First line: `DONE <sha>` only if all required steps passed, else `BLOCKED <reason>`. Name tested/resulting SHA(s), skipped optional checks and log links; failing tests. ≤5 lines, table. `DONE` ≠ accepted.
