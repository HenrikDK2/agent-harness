# Performance invariants

Preserve these fast paths; their guards do not rely on timing. The gain is the baseline a replacement must match.

## CLI1
- **Where:** [`bin/agent:923`](../../bin/agent#L923)
- **Technique:** One outline scan and find cleanup; no `dirname` on Python dispatch.
- **Gain:** outline 6.36 → 4.55 ms; find 7.45 → 6.47 ms
- **Guard:** [`test_dispatch_cost`](../../tests/agent.py#L206): installed-path launches, outline parity

## CLI2
- **Where:** [`start.py:2`](../../lib/start.py#L2), [`cli.py:4`](../../lib/cli.py#L4), [`resume.py:137`](../../lib/resume.py#L137), [`branch.py:2`](../../lib/branch.py#L2)
- **Technique:** Private bytecode cache outside the checkout; imports per command; no option parser for plain `tools` calls; one Python for `log resume`, `branch`, and `branch list`.
- **Gain:** symbol 57 → 41 ms; `log list` 56 → 41; `tools search` 37 → 19; `log resume` 122 → 56; `branch list` 127 → 37. First call per version still compiles.
- **Guard:** [`tests/startup.py`](../../tests/startup.py): cache safety, imports, launches, parity

## RET1
- **Where:** [`cli.py:665`](../../lib/cli.py#L665), [`store.py:499,688`](../../lib/store.py#L499)
- **Technique:** Validate skipped JSON envelopes in SQLite without Python decoding. Compare ordered manifest JSON against the live row to avoid no-op writes.
- **Gain:** text 216 → 122 ms; symbol 219 → 172 ms; unchanged index 272 → 0 write blocks
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): payload reads, parity, missing or invalid coverage, no-op writes, single splitting

## PROMPT1
- **Where:** [`shared.md`](../agents/rules/shared.md), [`runner.md`](../agents/roles/runner.md)
- **Technique:** Trim repeated includes, preserving policy.
- **Gain:** 1,250 → 1,171 `o200k_base` tokens; 1,199 since the quiet rule covers reminders; 2,965 raw UTF-8 bytes across `shared.md` + `runner.md`
- **Guard:** [`tests/policy_perf.py`](../../tests/policy_perf.py): 4,953 raw UTF-8 bytes maximum, include order, required policy

## CAP1
- **Where:** [`cargo.py:28`](../../lib/cargo.py#L28), [`artifacts.py:278,295`](../../lib/artifacts.py#L278)
- **Technique:** Skip ANSI regex on plain lines; format emitted labels only. Bound range scans, not checksum verification.
- **Gain:** 100,000 lines: summary 242 → 138 ms; early range 32.5 → 2.9 ms
- **Guard:** [`tests/capture_perf.py`](../../tests/capture_perf.py): summary parity and work counts, bounded scan, full checksum, corruption rejection, archive scope

## CAP2
- **Where:** [`cargo.py:33`](../../lib/cargo.py#L33)
- **Technique:** Check Cargo suites in order and prefilter capture lines.
- **Gain:** 100,000 lines: 311 → 69 ms CPU
- **Guard:** [`tests/capture_perf.py`](../../tests/capture_perf.py): ordered-suite checks, prefilter work

## CTX2
- **Where:** [`query.py:275,296`](../../lib/query.py#L275)
- **Technique:** Index owners once per matching file for caller lookup.
- **Gain:** baseline 585 ms for 6,000 rows/calls; after: n/a
- **Guard:** [`tests/agent.py`](../../tests/agent.py): owner lookup work count, context output

## BATCH2
- **Where:** [`cli.py:536`](../../lib/cli.py#L536), [`store.py:612`](../../lib/store.py#L612)
- **Technique:** Resolve exact mixed retrieval keys in one requested-key pass; defer parsing for manifest-only requests.
- **Gain:** baseline 1,309 ms for 64 `get` over 16,000 declarations; after: n/a
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): mixed exact results, parser deferral

## RANK1, ID1, GC1
- **Where:** [`query.py:83`](../../lib/query.py#L83), [`store.py:261`](../../lib/store.py#L261), [`cli.py:1120`](../../lib/cli.py#L1120)
- **Technique:** Split a row into words only if it holds a stem; hash IDs on demand; no garbage collection in one-shot queries.
- **Gain:** 7,800 files: symbol 13.8 → 3.5 s; get 3.9 → 2.1 s
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): words split, IDs hashed, stem parity

## PARSE1, PARSE2
- **Where:** [`structure.py:167`](../../lib/structure.py#L167), [`rust.py:49`](../../lib/rust.py#L49), [`store.py:293`](../../lib/store.py#L293)
- **Technique:** Visit only the syntax nodes that matter; parse on every core (Linux); write in short transactions.
- **Gain:** 7,800 files on 4 cores: first index 19.9 → 5.3 s
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): nodes looked at, parity with one core, lost workers, lock held per batch

## REUSE1
- **Where:** [`reuse.py:197`](../../lib/reuse.py#L197)
- **Technique:** Cache comment-stripped file digests on disk by tool, script and blob SHA; batch `git ls-files -s -v -z` into one subprocess.
- **Gain:** `tests/reuse.py` (6 tests): 19.06 → 12.01 s
- **Guard:** [`tests/reuse.py`](../../tests/reuse.py): comment-only vs code edits, cache invalidation on script change, unchanged reuse

## DOC1
- **Where:** [`harness.py:620`](../../lib/harness.py#L620)
- **Technique:** Skip in-repo self-comparison and use a single `diff -qr` fast path in consumers before per-file reporting.
- **Gain:** `bin/agent harness doctor` (in-repo): 269 → 59 ms median
- **Guard:** [`tests/check-harness`](../../tests/check-harness): consumer parity and drift detection

## HOOK1
- **Where:** [`lib/claude-lookups.mjs:10`](../../lib/claude-lookups.mjs#L10)
- **Technique:** Regex prefilter skips imports for non-lookups; private `.mjs` strip cache outside the checkout skips Node TypeScript parsing on warm lookups.
- **Gain:** `claude-lookups.mjs` (`git status`): 176 → 59 ms; warm lookups (`rg`/`tail -f`): 184 → 87 ms median, 59.5 → 26.7 MB RSS
- **Guard:** [`tests/upgrade.py`](../../tests/upgrade.py): hook rewrite, pass-through parity, cache hit and symlink fallback

## CLI3
- **Where:** [`cli.py:293`](../../lib/cli.py#L293), [`start.py:18`](../../lib/start.py#L18), [`analysis.py:9`](../../lib/analysis.py#L9)
- **Technique:** Parse literal operands and exact long options without constructing argparse. Fall back to the full parser for diagnostics and other forms. Check private bytecode directories without attempting to recreate them on warm launches. Load analysis dependencies when the selected operation needs them.
- **Gain:** Symbol median 86.9 → 71.1 ms cold and 56.7 → 42.2 ms warm. Flat-file data describe 48.1 → 32.0 ms warm.
- **Guard:** [`tests/startup.py`](../../tests/startup.py): exact option parity, hot imports, and private cache ownership, permissions, symlink rejection and warm mkdir counts.

## CLI4
- **Where:** [`bin/agent:110,1196,1637`](../../bin/agent#L110)
- **Technique:** Replace the terminal shell with awk for batch read and outline. Run rg in the left pipeline process and launch the formatter directly while the parent retains cleanup. Print general help with the shell builtin.
- **Gain:** Warm p50 batch read 6.1 → 5.7 ms, rg find miss 10.3 → 10.0 ms, outline 8.7 → 8.2 ms. The rg find path uses four child processes instead of six.
- **Guard:** [`tests/startup.py`](../../tests/startup.py): shell process IDs, exact UTF-8 output and Bash lastpipe cleanup.

## RET2
- **Where:** [`store.py:392,481`](../../lib/store.py#L392), [`cli.py:416,529`](../../lib/cli.py#L416)
- **Technique:** Check the schema once on warm opens and initialize missing tables. Avoid the unchanged-manifest path set and empty parser batch. Share root discovery during absolute option normalization and format only the page window plus lookahead.
- **Gain:** Warm index status 55.0 → 40.9 ms and refresh 54.5 → 40.5 ms with CLI3. Warm DDL statements 4 → 0. A query with absolute scope and path uses three Git processes instead of four.
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py), [`tests/startup.py`](../../tests/startup.py): no-op reads and writes, stale file and legacy schema coverage, page ID counts and Git process counts.

## RANK2
- **Where:** [`query.py:60`](../../lib/query.py#L60)
- **Technique:** Select ranking fields and weights once per query, then reuse the raw and normalized fields for each candidate.
- **Gain:** Ranking 8,000 Markdown sections 18.733 → 10.642 ms median.
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): field access counts, term scores and RANK1 parity.

## PARSE3
- **Where:** [`structure.py:41`](../../lib/structure.py#L41)
- **Technique:** Bind heading and underline regexes once per document and the closing fence regex once per opener.
- **Gain:** Parsing 8,000 Markdown sections 45.564 → 21.554 ms median.
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): bounded regex dispatch, heading and fence ranges, CRLF and the 2 MB boundary.

## LINK1
- **Where:** [`links.py:96`](../../lib/links.py#L96)
- **Technique:** Run link regexes only on lines with the relevant delimiters, decode percent escapes only when present and avoid inserting missing anchors.
- **Gain:** Scanning 8,000 Markdown sections 26.991 → 13.211 ms median.
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): fixed regex work as prose grows, reference and percent-encoded destinations, and fenced text.

## DIFF1
- **Where:** [`changes.py:30`](../../lib/changes.py#L30)
- **Technique:** Queue declaration positions by kind and qualified name, then track consumed positions for rename candidates and ordered additions.
- **Gain:** Matching 8,000 declarations in reverse order 8,964.400 → 14.358 ms median.
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): two qualified-name reads per matching pair, duplicate encounter order and changed, moved, renamed, removed and added results.

## DATA1
- **Where:** [`data.py:175`](../../lib/data.py#L175)
- **Technique:** Resume the suffix search for each case-folded header. Load SQLite only for SQL and SQLite input.
- **Gain:** Resolving 8,000 duplicate headers 7,180.420 → 7.072 ms median.
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py), [`tests/startup.py`](../../tests/startup.py): suffix construction count, collisions with existing names and flat-file imports.

## GRAPH1
- **Where:** [`query.py:358`](../../lib/query.py#L358)
- **Technique:** Count dead-code and importance call sites directly from records. Stream import lists without copying all edges.
- **Gain:** Peak traced allocation for importance over 16,000 call edges 1,548,663 → 4,143 bytes. Warm graph importance p50 64.7 → 49.3 ms.
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): exact counts and peak allocation below 64,000 bytes.

## CRATES1
- **Where:** [`crates.py:651`](../../lib/crates.py#L651)
- **Technique:** Stop formatting crate rows and reading their manifest notes once the full listing exceeds the byte budget. Reuse printable strings as-is.
- **Gain:** Formatting 400 crates with eight-character target suffixes 29.674 → 3.915 ms median. A 400-crate fixture with oversized target names 1,025.601 → 0.146 ms.
- **Guard:** [`tests/retrieval_perf.py`](../../tests/retrieval_perf.py): manifest read counts across line and byte caps, UTF-8 truncation and the retained autotests note.

## CHK1
- **Where:** [`checks.py:147,255`](../../lib/checks.py#L147), [`digest.py:222`](../../lib/digest.py#L222)
- **Technique:** Prefilter TAP, unittest and digest lines before regex matching; index pytest section headings once per summary; skip ANSI regexes on plain logs while stripping per line when ESC is present.
- **Gain:** Pure-Python git discovery and capture/digest optimizations cut `branch list` 42%, `branch metrics` 40%, `branch status` 35%, `log resume` 28%, and bound regex work on 10,000-line passing logs.
- **Guard:** [`tests/capture_perf.py`](../../tests/capture_perf.py): `_FAIL_LINE` call counts, single `_pytest_sections` index pass, `NOISE.match` bound, Unicode/BEL-OSC/git-discovery parity.

## MET1
- **Where:** [`metrics.py:62,200`](../../lib/metrics.py#L62), [`usage.py:145`](../../lib/usage.py#L145), [`tooluse.py:153,257`](../../lib/tooluse.py#L153)
- **Technique:** Extract step counters in one pass, parse timestamps lazily during streak walks, share compaction timestamps across `metrics` and `tooluse`, and precompute ceiling step pairs once per session.
- **Gain:** Bounds timestamp parsing and compaction indexing across large multi-session storm/metrics reports while preserving exact output.
- **Guard:** [`tests/storms.py`](../../tests/storms.py): shared compaction index, lazy timestamp parsing, and exact metrics/tooluse parity.

## COMP1
- **Where:** [`hidden.ts:240`](../../.opencode/compact/hidden.ts#L240), [`logic.ts:456,507,576`](../../.opencode/compact/logic.ts#L456), [`receipts.ts:171`](../../.opencode/compact/receipts.ts#L171), [`shell-guard.ts:567`](../../.opencode/compact/shell-guard.ts#L567)
- **Technique:** Skip assignment lexing when no `=` is present, prefilter receipt truncation checks, compute elided overlap lengths arithmetically, slice only active Myers diagonals and trim unchanged diff prefix/suffix in one pass.
- **Gain:** Zero assignment-lexer regex calls on plain commands, bounded Myers trace allocation and exact replay parity across all five surface cache scenarios.
- **Guard:** [`shell-guard.test.ts`](../../.opencode/compact/shell-guard.test.ts), [`hidden.test.ts`](../../.opencode/compact/hidden.test.ts), [`logic.test.ts`](../../.opencode/compact/logic.test.ts), [`receipts.test.ts`](../../.opencode/compact/receipts.test.ts): zero regex/slice work on plain commands, active-window Myers trace, exact diff/receipt parity.

To measure again: [replays](../guides/agent/replay.md).

## Sources

- [SQLite isolation](https://sqlite.org/isolation.html): compare manifests inside the write statement.
- [`git cat-file`](https://git-scm.com/docs/git-cat-file): batch object reads for pinned retrieval.
- [Claude prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching): size alone does not establish cache hits, latency or cost.

## Backlog

Benchmark speculative ranking, session locking and parser discovery before adoption. No hybrid retrieval planned.
