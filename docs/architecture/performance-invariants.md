# Performance invariants

Preserve these fast paths and use their guards to catch regressions without relying on wall-clock thresholds.

| ID / path:line | Why | Measured (before → after) | Guards |
|---|---|---|---|
| CLI1 / [`bin/agent:159,260,320`](../../bin/agent#L159) | Classify shell shebangs in the outline scan, clean up find once, and resolve the Python entry point without `dirname`. | 20 warm runs, medians, `e5f841f` → `33d831c`: `bin/agent outline bin/branch` 6.36 → 4.55 ms; `bin/agent find bin/agent bin/agent` 7.45 → 6.47 ms. | [`test_dispatch_cost`](../../tests/agent.py#L94) counts tool launches and checks outline output on the installed path. |
| RET1 / [`bin/retrieval/cli.py:162`](../../bin/retrieval/cli.py#L162), [`store.py:139,199`](../../bin/retrieval/store.py#L139) | Skip irrelevant cached payloads, not coverage checks. Compare ordered manifest JSON against the live SQLite row to avoid no-op writes without trusting a stale snapshot. | 120 Python + 120 Markdown files, 80 declarations each; five warm runs, medians: text helper (`--limit 2`) 216 → 112 ms, symbol 219 → 178 ms. Unchanged index: 272 → 0 write blocks. | [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py) checks payload-read counts, result parity, missing coverage, no-op writes, and single splitting. |
| PROMPT1 / [`shared.md:3`](../agents/rules/shared.md#L3), [`shared-shell.md:3`](../agents/rules/shared-shell.md#L3), [`runner.md:1`](../agents/roles/runner.md#L1) | Trim repeated prompt includes without dropping rules or gates. | Across those three files: 1,250 → 1,171 `o200k_base` tokens; −413 bytes. No inference measured. | Review rule parity, recount with the same tokenizer, and check installed `{file:...}` targets (`bin/check-harness`). |

## Combined benchmark

Run [`python3 tests/taskperf.py <sha>`](../../tests/taskperf.py) for each revision on the same host. The offline fixture checks indexed retrieval, read deduplication, capture and log recovery, and resume evidence together. It reports cold/warm median and p95; Cargo is simulated, so this is not a real build benchmark.

## Sources

- [SQLite isolation](https://sqlite.org/isolation.html): why the manifest comparison belongs in the write statement.
- [`git cat-file`](https://git-scm.com/docs/git-cat-file): batch object reads for pinned retrieval.
- [Claude prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching): prompt size alone does not establish cache hits, latency, or cost.

## Backlog

Measure CAP1 separately. Benchmark speculative ranking, session locking, and parser discovery before adoption. No hybrid retrieval planned.
