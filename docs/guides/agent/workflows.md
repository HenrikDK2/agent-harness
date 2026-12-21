# Capture, resume and tool exposure

[Parity](parity.md). Pins cover documented workflows. RTK’s README groups command families; individual filters remain unverified.

- [RTK README](https://github.com/rtk-ai/rtk/blob/a73d9bb7546d175c1fcf2cf3bc9a0dd3e1bd6caa/README.md)
- [Context Mode Tools](https://github.com/mksglu/context-mode/blob/5efa794a93d613a066d0b32aa38291ed68c9274b/README.md#tools)
- [Tool Search SDK inventory](https://github.com/anthropics/anthropic-sdk-python/blob/bf66a99f6773d0df1946f966f28df46e65737af8/api.md): BM25 and regex 20251119, results and errors.

| Capability | Native equivalent | Enforcement | Test | Status |
|---|---|---|---|---|
| RTK tests, raw recovery | run, log | argv, runner, checksum | capture, noisy_failure, installed_guard, cargo_replay | Tested Cargo libtest |
| Builds, lint, other runners | direct | role | compare grouped diagnostics against raw | Open: no adapters |
| Git, files, logs, containers | diff, read, log | guard | verify omitted failures per family | Partial: no general filters |
| Hooks, pipelines, proxy, gain | guard, profile | plugin | compare accepted cost | Partial: no proxy or billing |
| ctx_execute ctx_batch | run, batched reads | one authorized argv | test batch isolation | Partial: sandbox execution excluded |
| ctx_index ctx_search | index, section, log | local | agent; imported URL | Partial: no fetch |
| ctx_resume ctx_stats | resume, stats, record IDs | ledger, verified receipts | installed_guard, archive_pages; recover after live compaction | Partial: manual recovery |
| ctx_doctor ctx_upgrade ctx_purge | check-harness, installer, invalidate | explicit | purge one session | Partial: no selective purge |
| Tool Search deferred discovery | static role pruning only | context hook | activate one deferred schema on demand; verify others stay absent | Open: no dynamic Tool Search |
| BM25, regex, results/errors | CLI help | none | resolve typo, unknown tool, denied role | Open: no searchable schema registry |
