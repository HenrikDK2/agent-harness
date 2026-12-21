# bin/agent

Run from the checkout root. For one question, start without an index:

```sh
bin/agent find 'fn render' src
bin/agent outline src/lib.rs
bin/agent read src/lib.rs 12-36
```

These need a POSIX shell, awk and rg or grep. `bin/peek` forwards these three commands. Keep using full native reads for instructions.

## Repeated questions

Use Git and Python 3.10+ with SQLite. For Rust syntax, install the [pins](../../../bin/retrieval/requirements.txt) in the active virtual environment (`python3 -m pip install -r .agent-harness/bin/retrieval/requirements.txt` in a consumer). Without them Rust results are heuristic. Refresh after changing parsers.

```sh
bin/agent index refresh .
bin/agent symbol render . --lang rust --fuzzy
bin/agent section 'draw order' . --preview
bin/agent context 'render order' . --budget 1800 --json
bin/agent callers render --depth 2
bin/agent index refresh . --file src/lib.rs
```

Replace `.` with a directory to index less. Use the same scope on queries (`--scope src` for analysis). `index status`, `index resolve` and `index invalidate` take that scope too. After renames refresh the scope. `--path`, `--kind`, `--field`, `--limit` and `--offset` narrow results.

- Browse `tree`, `symbols`, `docs`, `toc --nested`. Search bodies with `text PHRASE`.
- Request `--source` for a unique exact name, or replace the query with comma-separated IDs. `section ID --neighbors` shows nearby headings; `--subtree` includes children. `get ID...` batches mixed excerpts.
- Index both commits with `index refresh . --sha FULL_SHA`. Run `diff BASE_SHA --sha HEAD_SHA --callers`. Confirm findings with pinned Git review.
- `bin/agent --help` covers entry points; `bin/agent help` lists indexed queries.

[Capture and resume](capture.md) · [Limits](limits.md) · [Parity](parity.md) · [Measurements](anima.md)
