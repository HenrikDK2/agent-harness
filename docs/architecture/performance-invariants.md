# Performance invariants

Preserve these fast paths; their guards do not rely on timing. The gain is the baseline a replacement must match.

| ID / path:line | Technique and why | Gain | Guard |
|---|---|---|---|
| CLI1 / [`bin/agent:480,782,924`](../../bin/agent#L480) | One outline scan and find cleanup; no `dirname` on Python dispatch. | outline 6.36 → 4.55 ms; find 7.45 → 6.47 ms | [`test_dispatch_cost`](../../tests/agent.py#L173): installed-path launches, outline parity |
| CLI2 / [`start.py`](../../bin/retrieval/start.py), [`cli.py`](../../bin/retrieval/cli.py), [`resume.py`](../../bin/retrieval/resume.py) | Private bytecode cache outside the checkout; imports per command; no option parser for plain `tools` calls; one Python for `log resume` and `branch list`. | symbol 57 → 41 ms; `log list` 56 → 41; `tools search` 37 → 19; `log resume` 122 → 56; `branch list` 127 → 37. First call per version still compiles. | [`tests/startup.py`](../../tests/startup.py): cache safety, imports, launches, parity |
| RET1 / [`cli.py:312`](../../bin/retrieval/cli.py#L312), [`store.py:325,461`](../../bin/retrieval/store.py#L325) | Validate skipped JSON envelopes in SQLite without Python decoding. Compare ordered manifest JSON against the live row to avoid no-op writes. | text 216 → 122 ms; symbol 219 → 172 ms; unchanged index 272 → 0 write blocks | [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): payload reads, parity, missing or invalid coverage, no-op writes, single splitting |
| PROMPT1 / [`shared.md`](../agents/rules/shared.md), [`runner.md`](../agents/roles/runner.md) | Trim repeated includes, preserving policy. | 1,250 → 1,171 `o200k_base` tokens; 1,199 since the quiet rule covers reminders; 2,957 bytes since the shell rules moved into `shared.md` (tokens not re-measured) | [`tests/policy_perf.py`](../../tests/policy_perf.py): 4,953 raw UTF-8 bytes maximum, include order, required policy |
| CAP1 / [`cargo.py:27`](../../bin/retrieval/cargo.py#L27), [`artifacts.py:190,212`](../../bin/retrieval/artifacts.py#L190) | Skip ANSI regex on plain lines; format emitted labels only. Bound range scans, not checksum verification. | 100,000 lines: summary 242 → 138 ms; early range 32.5 → 2.9 ms | [`tests/capture_perf.py`](../../tests/capture_perf.py): summary parity and work counts, bounded scan, full checksum, corruption rejection, archive scope |
| CAP2 / [`cargo.py:33`](../../bin/retrieval/cargo.py#L33) | Check Cargo suites in order and prefilter capture lines. | 100,000 lines: 311 → 69 ms CPU | [`tests/capture_perf.py`](../../tests/capture_perf.py): ordered-suite checks, prefilter work |
| CTX2 / [`query.py:230,251`](../../bin/retrieval/query.py#L230) | Index owners once per matching file for caller lookup. | baseline 585 ms for 6,000 rows/calls; after: n/a | [`tests/agent.py`](../../tests/agent.py): owner lookup work count, context output |
| BATCH2 / [`cli.py:188`](../../bin/retrieval/cli.py#L188), [`store.py:419`](../../bin/retrieval/store.py#L419) | Resolve exact mixed retrieval keys in one requested-key pass; defer parsing for manifest-only requests. | baseline 1,309 ms for 64 `get` over 16,000 declarations; after: n/a | [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): mixed exact results, parser deferral |
| RANK1, ID1, GC1 / [`query.py`](../../bin/retrieval/query.py), [`store.py`](../../bin/retrieval/store.py), [`cli.py`](../../bin/retrieval/cli.py) | Split a row into words only if it holds a stem; hash IDs on demand; no garbage collection in one-shot queries. | 7,800 files: symbol 13.8 → 3.5 s; get 3.9 → 2.1 s | [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): words split, IDs hashed, stem parity |
| PARSE1, PARSE2 / [`structure.py`](../../bin/retrieval/structure.py), [`rust.py`](../../bin/retrieval/rust.py), [`store.py`](../../bin/retrieval/store.py) | Visit only the syntax nodes that matter; parse on every core (Linux); write in short transactions. | 7,800 files on 4 cores: first index 19.9 → 5.3 s | [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): nodes looked at, parity with one core, lost workers, lock held per batch |

To measure again: [replays](../guides/agent/replay.md).

## Sources

- [SQLite isolation](https://sqlite.org/isolation.html): compare manifests inside the write statement.
- [`git cat-file`](https://git-scm.com/docs/git-cat-file): batch object reads for pinned retrieval.
- [Claude prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching): size alone does not establish cache hits, latency or cost.

## Backlog

Benchmark speculative ranking, session locking and parser discovery before adoption. No hybrid retrieval planned.
