# bin/agent

Run from the checkout root. Start without an index:

```sh
bin/agent find 'fn render' src
bin/agent outline src/lib.rs
bin/agent read src/lib.rs 12-36
bin/agent read src/lib.rs:12-36 src/main.rs:1-20
bin/agent data rows.csv --sql 'SELECT max(ms) FROM data'
```

Requires POSIX shell, awk and rg/grep. `data` reads CSV, JSONL and SQLite. Keep mandatory reads native.

Plan reads together. Merge adjacent or overlapping ranges within budget. Batch distant [log excerpts](capture.md) or indexed names. Check each for errors, truncation. Wait for results that decide later reads.

## Repeated questions

Needs Git and Python 3.10+ with SQLite. For Rust syntax, install the [pins](../../../bin/retrieval/requirements.txt) in the active virtual environment (`python3 -m pip install -r .agent-harness/bin/retrieval/requirements.txt` in a consumer). Without them Rust results are heuristic. `around` shows a definition and every line using its name.

```sh
bin/agent index refresh .
bin/agent symbol render . --lang rust --fuzzy
bin/agent section 'draw order' . --preview
bin/agent context 'render order' . --budget 1800 --json
bin/agent around render --scope .
bin/agent index refresh . --file src/lib.rs
```

Replace `.` with a directory to index less. Use the same scope on queries (`--scope src` for analysis). `index status`, `index resolve` and `index invalidate` take that scope too. After renames refresh the scope. `--path`, `--kind`, `--field`, `--limit` and `--offset` narrow results.

- Browse `tree`, `symbols`, `docs`, `toc --nested`. Search bodies with `text PHRASE`.
- Use `--source` for unique exact names. `section ID --neighbors` shows nearby headings; `--subtree` includes children. `get NAME_OR_ID... --scope src` batches mixed excerpts.
- Index both commits with `index refresh . --sha FULL_SHA`. Run `diff BASE_SHA --sha HEAD_SHA --callers`. Confirm findings with pinned Git review.
- `cite ID --sha SHA` returns physical source coordinates. Replay with `range PATH START-END --sha SHA --hash HASH` after moves.
- `bin/agent --help` covers entry points; `bin/agent help` lists indexed queries.

## Local analysis

`index watch . --interval 2` polls until stopped. Check `index watch-status` and `index status`. Use `overview`, `taxonomy`, `coverage`, `doc-impact ID`, `complexity`, `layers src:internal` and `cross OTHER_INDEXED_ROOT` for leads. Binary document lines refer to cached text; PDF needs `pdftotext`. Check omissions.

For compiler evidence, run `node .agent-harness/bin/retrieval/typescript.mjs /absolute/typescript.js a.ts b.ts >target/proof.json` in a clean tree with ignored `target/`. Index that SHA; use `refs ID --sha SHA --evidence target/proof.json`. `runtime --sha SHA --evidence FILE` takes JSON with `kind: runtime`, `sha`, `hashes` (path to SHA-256), and `rows` of `[definitionPath,line,usePath,line,hits]`. Trust only local producers.

[Capture and resume](capture.md) · [Limits](limits.md) · [Parity](parity.md) · [Measurements](anima.md)
