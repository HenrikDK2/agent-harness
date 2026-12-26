# Performance invariants

Preserve these fast paths; their guards do not rely on timing. The gain is the baseline a replacement must match.

## CLI1
- **Where:** [`bin/agent:867`](../../bin/agent#L867)
- **Technique:** One outline scan and find cleanup; no `dirname` on Python dispatch.
- **Gain:** outline 6.36 → 4.55 ms; find 7.45 → 6.47 ms
- **Guard:** [`test_dispatch_cost`](../../tests/agent.py#L205): installed-path launches, outline parity

## CLI2
- **Where:** [`start.py:2`](../../bin/retrieval/start.py#L2), [`cli.py:4`](../../bin/retrieval/cli.py#L4), [`resume.py:120`](../../bin/retrieval/resume.py#L120), [`bin/branch:1024`](../../bin/branch#L1024)
- **Technique:** Private bytecode cache outside the checkout; imports per command; no option parser for plain `tools` calls; one Python for `log resume` and `branch list`.
- **Gain:** symbol 57 → 41 ms; `log list` 56 → 41; `tools search` 37 → 19; `log resume` 122 → 56; `branch list` 127 → 37. First call per version still compiles.
- **Guard:** [`tests/startup.py`](../../tests/startup.py): cache safety, imports, launches, parity

## RET1
- **Where:** [`cli.py:342`](../../bin/retrieval/cli.py#L342), [`store.py:407,594`](../../bin/retrieval/store.py#L407)
- **Technique:** Validate skipped JSON envelopes in SQLite without Python decoding. Compare ordered manifest JSON against the live row to avoid no-op writes.
- **Gain:** text 216 → 122 ms; symbol 219 → 172 ms; unchanged index 272 → 0 write blocks
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): payload reads, parity, missing or invalid coverage, no-op writes, single splitting

## PROMPT1
- **Where:** [`shared.md`](../agents/rules/shared.md), [`runner.md`](../agents/roles/runner.md)
- **Technique:** Trim repeated includes, preserving policy.
- **Gain:** 1,250 → 1,171 `o200k_base` tokens; 1,199 since the quiet rule covers reminders; 3,012 raw UTF-8 bytes across `shared.md` + `runner.md`
- **Guard:** [`tests/policy_perf.py`](../../tests/policy_perf.py): 4,953 raw UTF-8 bytes maximum, include order, required policy

## CAP1
- **Where:** [`cargo.py:27`](../../bin/retrieval/cargo.py#L27), [`artifacts.py:249,266`](../../bin/retrieval/artifacts.py#L249)
- **Technique:** Skip ANSI regex on plain lines; format emitted labels only. Bound range scans, not checksum verification.
- **Gain:** 100,000 lines: summary 242 → 138 ms; early range 32.5 → 2.9 ms
- **Guard:** [`tests/capture_perf.py`](../../tests/capture_perf.py): summary parity and work counts, bounded scan, full checksum, corruption rejection, archive scope

## CAP2
- **Where:** [`cargo.py:33`](../../bin/retrieval/cargo.py#L33)
- **Technique:** Check Cargo suites in order and prefilter capture lines.
- **Gain:** 100,000 lines: 311 → 69 ms CPU
- **Guard:** [`tests/capture_perf.py`](../../tests/capture_perf.py): ordered-suite checks, prefilter work

## CTX2
- **Where:** [`query.py:268,289`](../../bin/retrieval/query.py#L268)
- **Technique:** Index owners once per matching file for caller lookup.
- **Gain:** baseline 585 ms for 6,000 rows/calls; after: n/a
- **Guard:** [`tests/agent.py`](../../tests/agent.py): owner lookup work count, context output

## BATCH2
- **Where:** [`cli.py:218`](../../bin/retrieval/cli.py#L218), [`store.py:518`](../../bin/retrieval/store.py#L518)
- **Technique:** Resolve exact mixed retrieval keys in one requested-key pass; defer parsing for manifest-only requests.
- **Gain:** baseline 1,309 ms for 64 `get` over 16,000 declarations; after: n/a
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): mixed exact results, parser deferral

## RANK1, ID1, GC1
- **Where:** [`query.py:75`](../../bin/retrieval/query.py#L75), [`store.py:205`](../../bin/retrieval/store.py#L205), [`cli.py:754`](../../bin/retrieval/cli.py#L754)
- **Technique:** Split a row into words only if it holds a stem; hash IDs on demand; no garbage collection in one-shot queries.
- **Gain:** 7,800 files: symbol 13.8 → 3.5 s; get 3.9 → 2.1 s
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): words split, IDs hashed, stem parity

## PARSE1, PARSE2
- **Where:** [`structure.py:152`](../../bin/retrieval/structure.py#L152), [`rust.py:49`](../../bin/retrieval/rust.py#L49), [`store.py:237`](../../bin/retrieval/store.py#L237)
- **Technique:** Visit only the syntax nodes that matter; parse on every core (Linux); write in short transactions.
- **Gain:** 7,800 files on 4 cores: first index 19.9 → 5.3 s
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): nodes looked at, parity with one core, lost workers, lock held per batch

## REUSE1
- **Where:** [`reuse.py:141`](../../bin/retrieval/reuse.py#L141)
- **Technique:** Cache comment-stripped file digests on disk by tool, script and blob SHA; batch `git ls-files -s -v -z` into one subprocess.
- **Gain:** `tests/reuse.py` (6 tests): 19.06 → 12.01 s
- **Guard:** [`tests/reuse.py`](../../tests/reuse.py): comment-only vs code edits, cache invalidation on script change, unchanged reuse

## DOC1
- **Where:** [`bin/harness-doctor:74`](../../bin/harness-doctor#L74)
- **Technique:** Skip in-repo self-comparison and use a single `diff -qr` fast path in consumers before per-file reporting.
- **Gain:** `bin/harness-doctor` (in-repo): 269 → 59 ms median
- **Guard:** [`bin/check-harness`](../../bin/check-harness): consumer parity and drift detection

## HOOK1
- **Where:** [`bin/claude-lookups.mjs:10`](../../bin/claude-lookups.mjs#L10)
- **Technique:** Regex prefilter skips imports for non-lookups; private `.mjs` strip cache outside the checkout skips Node TypeScript parsing on warm lookups.
- **Gain:** `claude-lookups.mjs` (`git status`): 176 → 59 ms; warm lookups (`rg`/`tail -f`): 184 → 87 ms median, 59.5 → 26.7 MB RSS
- **Guard:** [`tests/upgrade.py`](../../tests/upgrade.py): hook rewrite, pass-through parity, cache hit and symlink fallback

To measure again: [replays](../guides/agent/replay.md).

## Sources

- [SQLite isolation](https://sqlite.org/isolation.html): compare manifests inside the write statement.
- [`git cat-file`](https://git-scm.com/docs/git-cat-file): batch object reads for pinned retrieval.
- [Claude prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching): size alone does not establish cache hits, latency or cost.

## Backlog

Benchmark speculative ranking, session locking and parser discovery before adoption. No hybrid retrieval planned.
