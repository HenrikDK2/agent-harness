# Performance invariants

Preserve these fast paths; their guards do not rely on timing.

| ID / path:line | Why | Measured (before → after) | Guards |
|---|---|---|---|
| CLI1 / [`bin/agent:159,260,320`](../../bin/agent#L159) | One outline scan and find cleanup; no `dirname` on Python dispatch. | 20 warm runs, medians, `e5f841f` → `33d831c`: `bin/agent outline bin/branch` 6.36 → 4.55 ms; `bin/agent find bin/agent bin/agent` 7.45 → 6.47 ms. | [`test_dispatch_cost`](../../tests/agent.py#L94): installed-path launches and outline parity. |
| CLI2 / [`start.py`](../../bin/retrieval/start.py), [`cli.py`](../../bin/retrieval/cli.py), [`resume.py`](../../bin/retrieval/resume.py) | Private bytecode cache outside the checkout; imports per command; no option parser for plain `tools` calls; one Python for `log resume` and `branch list`. | `ab9769e`, 21 alternating runs, warm medians: symbol 57 → 41 ms, `log list` 56 → 41, `tools search` 37 → 19, `log resume` 122 → 56, `branch list` (5 ledgers) 127 → 37. The first call per harness version compiles, about as slow as before. | [`tests/startup.py`](../../tests/startup.py): cache safety, imports, launches, parity. Timing: [`tests/command_perf.py`](../../tests/command_perf.py). |
| RET1 / [`bin/retrieval/cli.py:162`](../../bin/retrieval/cli.py#L162), [`store.py:151,211`](../../bin/retrieval/store.py#L151) | Validate skipped JSON envelopes in SQLite without Python decoding. Compare ordered manifest JSON against the live row to avoid no-op writes. | `4a1c37e`, 120 Python + 120 Markdown files, 80 declarations each; five warm runs, medians: text helper (`--limit 2`) 216 → 122 ms, symbol 219 → 172 ms. Unchanged index: 272 → 0 write blocks. | [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): payload reads, parity, missing or invalid coverage, no-op writes, single splitting. |
| PROMPT1 / [`shared.md:3`](../agents/rules/shared.md#L3), [`shared-shell.md:3`](../agents/rules/shared-shell.md#L3), [`runner.md:1`](../agents/roles/runner.md#L1) | Trim repeated includes, preserving policy. | Three files: 1,250 → 1,171 `o200k_base` tokens; −413 bytes. No inference measured. | [`tests/policy_perf.py`](../../tests/policy_perf.py): 4,760 raw UTF-8 bytes maximum, include order, required policy. |
| CAP1 / [`bin/retrieval/cargo.py:23`](../../bin/retrieval/cargo.py#L23), [`artifacts.py:127,149`](../../bin/retrieval/artifacts.py#L149) | Skip ANSI regex on plain lines; format emitted labels only. Bound range scans, not checksum verification. | `33b4c6f`, 100,000 plain + 2 libtest lines, warm medians: summary 241.97 → 138.10 ms; early range with checksum 32.52 → 2.94 ms. | [`tests/capture_perf.py`](../../tests/capture_perf.py): summary parity and work counts, bounded scan, full checksum, corruption rejection, archive scope. |
| CAP2 / [`bin/retrieval/cargo.py`](../../bin/retrieval/cargo.py) | Check Cargo suites in order and prefilter capture lines. | 100,000 debug lines, CPU: 310.73 → 68.78 ms. | [`tests/capture_perf.py`](../../tests/capture_perf.py): ordered-suite checks and prefilter work. |
| CTX2 / [`bin/retrieval/query.py`](../../bin/retrieval/query.py) | Index owners once per matching file for caller lookup. | 6,000 rows/calls: baseline 585 ms; candidate timing n/a. | [`tests/agent.py`](../../tests/agent.py): owner lookup work count and context output. |
| BATCH2 / [`bin/retrieval/cli.py`](../../bin/retrieval/cli.py) | Resolve exact mixed retrieval keys in one requested-key pass; defer parsing for manifest-only requests. | 64 `get` requests over 16,000 declarations: baseline 1,309 ms; candidate timing n/a. | [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): mixed exact results and parser deferral. |

## Combined benchmark

Run [`python3 tests/taskperf.py <sha>`](../../tests/taskperf.py) per revision on one host. The offline fixture reports cold/warm median and p95 across retrieval, read deduplication, capture, log recovery, and resume. Cargo is simulated.

## Sources

- [SQLite isolation](https://sqlite.org/isolation.html): compare manifests inside the write statement.
- [`git cat-file`](https://git-scm.com/docs/git-cat-file): batch object reads for pinned retrieval.
- [Claude prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching): size alone does not establish cache hits, latency, or cost.

## Backlog

Benchmark speculative ranking, session locking, and parser discovery before adoption. No hybrid retrieval planned.
