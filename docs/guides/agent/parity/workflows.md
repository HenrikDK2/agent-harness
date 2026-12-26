# Capture, resume and tool exposure

[Parity](README.md). Pins cover documented workflows. RTK’s README groups command families; individual filters remain unverified.

- [RTK README](https://github.com/rtk-ai/rtk/blob/a73d9bb7546d175c1fcf2cf3bc9a0dd3e1bd6caa/README.md)
- [Context Mode Tools](https://github.com/mksglu/context-mode/blob/5efa794a93d613a066d0b32aa38291ed68c9274b/README.md#tools)
- [Tool Search SDK inventory](https://github.com/anthropics/anthropic-sdk-python/blob/bf66a99f6773d0df1946f966f28df46e65737af8/api.md): BM25 and regex 20251119, results and errors.

| Capability | Native equivalent | Enforcement | Test | Status |
|---|---|---|---|---|
| RTK tests, raw recovery | run, log | argv, runner, checksum | capture, noisy_failure, installed_guard, cargo_replay | Tested Cargo libtest |
| Builds, lint, other runners | run --format check | role, literal argv | extended_capture; compare real runner versions to raw | Partial: Cargo, nextest and TAP fixtures; no general diagnostic grouping |
| Git, files, logs, containers | diff, read, log import, batch | guard | imports, extended_capture; recover container failures | Partial: no container or general Git output adapters |
| Hooks, pipelines, proxy, gain | guard, profile | plugin | preserve each pipeline exit and compare cost per accepted result | Partial: standalone guard lacks pipeline accounting; credential proxy and paid calls excluded |
| ctx_execute ctx_batch | run, batched reads | one authorized argv | isolate two commands and prevent writes escaping either sandbox | Partial: runner trusts checkout; no isolation backend for arbitrary execution |
| ctx_index ctx_search | index, section, log import/find | local | imports; refresh URL with changed content | Partial: offline files only; no fetch |
| ctx_resume ctx_stats | log resume, stats, record IDs | ledger and receipt | surface compact/compact-dirty; recover after host restart | Partial: live recovery of HEAD and receipt; volatile hook state |
| ctx_doctor ctx_upgrade ctx_purge | harness doctor, installer, session purge --session NAME | explicit | upgrade, analysis; expire individual archives safely | Partial: reading history only; masked evidence has separate retention |
| Tool Search discovery | tools search/load | role + permission | surface discovery: stable schemas, one selection | Tested OpenCode, four optional names only |
| BM25, regex, results/errors | tools search/regex/load | host names | surface discovery; rank overlapping description terms | Partial: BM25 over name tokens, bounded regex; no description search or provider API blocks |
