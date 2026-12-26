# bin/agent

From the checkout root, without an index:

```sh
bin/agent find 'fn render' src -i -g '*.rs' -C 3
bin/agent outline src/lib.rs src/main.rs
bin/agent read src/lib.rs 12-36 80-95
bin/agent read src/lib.rs:12-36 src/main.rs:1-20
bin/agent data rows.csv --sql 'SELECT max(ms) FROM data'
bin/agent crates [FILTER]  # crate test targets; cargo, Python 3.11+
```

Needs a POSIX shell, awk, and rg or grep.

Plan independent reads together; merge touching ranges. Batch distant [log excerpts](capture.md) or indexed names. Check every result for errors and truncation. Wait for results that decide later reads.

## Repeated questions

Needs Git and Python 3.10+ with SQLite. For Rust syntax, install [pins](../../../lib/requirements.txt): `python3 -m pip install -r .agent-harness/lib/requirements.txt`; else heuristic. `around` shows a definition and uses.

```sh
bin/agent index refresh .
bin/agent symbol render . --lang rust --fuzzy
bin/agent section 'draw order' . --preview
bin/agent context 'render order' . --budget 1800 --json
bin/agent around render --scope .
bin/agent index refresh . --file src/lib.rs
```

Replace `.` to index less; first query builds missing indexes. `--scope src` limits analysis, `index status`, `resolve`, `invalidate`. `--path`, `--kind`, `--field`, `--limit`, `--offset` narrow results.

- Groups: `graph <op>` (callers, impact, deps, dead), `links <op>` (list, backlinks, broken, orphans, doc-impact), `analyze <op>` (diff, symbols, toc, tree, cite, range, overview, complexity, layers, cross, runtime), `session <op>` (note, stats, snapshot, purge), `branch <op>`, `harness <sync|doctor>`.
- Browse `analyze tree`, `analyze symbols`, `analyze docs`, `analyze toc --nested`. Search bodies with `text PHRASE` or `refs NAME`.
- `--source` for unique exact names. `section ID --neighbors` / `--subtree`; `get NAME_OR_ID... --scope src` batches excerpts.
- Index commits: `index refresh . --sha FULL_SHA`; run `analyze diff BASE_SHA --sha HEAD_SHA --callers`. Confirm with pinned Git review.
- `analyze cite ID --sha SHA` gives physical coordinates; replay with `analyze range PATH START-END --sha SHA --hash HASH`.
- `bin/agent --help` covers entry points; `bin/agent help` lists indexed queries.

## Local analysis

`index watch . --interval 2` polls (`index watch-status`). Leads: `analyze overview|taxonomy|coverage|complexity|layers src:internal|cross OTHER_ROOT`, `links doc-impact ID`. Binary lines reference cached text (PDF needs `pdftotext`). Check omissions before citing.

Compiler evidence: `node .agent-harness/lib/typescript.mjs /absolute/typescript.js a.ts b.ts >target/proof.json` in a clean tree with ignored `target/`. Index that SHA; run `refs ID --sha SHA --evidence target/proof.json`. `analyze runtime --sha SHA --evidence FILE` takes `{kind: "runtime", sha, hashes, rows}` (`[defPath,line,usePath,line,hits]`). Trust local producers only; unobserved paths stay unknown.

[Lookups and guard](lookups.md), [capture and resume](capture.md), [limits](limits.md), [cache and cost](cache.md), [parity](parity/README.md), [replays](replay.md).
