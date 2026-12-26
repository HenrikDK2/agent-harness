# bin/agent

From the checkout root, without an index:

```sh
bin/agent find -e 'fn render' -e 'fn draw' src -g '*.rs'
bin/agent outline src/lib.rs src/main.rs
bin/agent read src/lib.rs 12-36 80-95
bin/agent read src/lib.rs:12-36 src/main.rs:1-20
bin/agent data rows.csv --sql 'SELECT max(ms) FROM data'
bin/agent crates [FILTER]  # crate test targets; needs cargo
bin/agent cargo-lock [--exclusive] CMD...  # shared build lock
```

Needs a POSIX shell, awk, and rg or grep. Use `--` before dash-prefixed paths.

Batch independent reads and [log excerpts](capture.md). Merge touching ranges and check results for truncation.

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

- Groups include `graph <op>`, `links <op>`, `analyze <op>`, `session <op>`, `branch <op>` and `harness <sync|doctor|check-paths>`.
- Browse `analyze tree`, `analyze symbols`, `analyze docs`, `analyze toc --nested`. Search bodies with `text PHRASE` or `refs NAME`.
- `--source` for unique exact names. `section ID --neighbors` / `--subtree`; `get NAME_OR_ID... --scope src` batches excerpts.
- Compare tracked worktree changes with `analyze diff [BASE]` or staged changes with `analyze diff --staged`. For two commits, index each with `index refresh . --sha FULL_SHA` and run `analyze diff BASE_SHA --sha HEAD_SHA --callers`.
- `analyze cite ID --sha SHA` gives physical coordinates; replay with `analyze range PATH START-END --sha SHA --hash HASH`.
- `bin/agent help <cmd>` shows command usage. Indexed queries also accept `bin/agent query <cmd> ...`.

## Local analysis

`index watch . --interval 2` polls (`index watch-status`). Leads: `analyze overview|taxonomy|coverage|complexity|layers src:internal|cross OTHER_ROOT`, `links doc-impact SECTION` (ID, heading or `FILE#ANCHOR`). Binary lines reference cached text (PDF needs `pdftotext`). Check omissions before citing.

Compiler evidence: `node .agent-harness/lib/typescript.mjs /absolute/typescript.js a.ts b.ts >target/proof.json` in a clean tree with ignored `target/`. Index that SHA; run `refs ID --sha SHA --evidence target/proof.json`. `analyze runtime --sha SHA --evidence FILE` takes `{kind: "runtime", sha, hashes, rows}` (`[defPath,line,usePath,line,hits]`). Trust local producers only; unobserved paths stay unknown.

[Lookups and guard](lookups.md), [capture and resume](capture.md), [limits](limits.md), [cache and cost](cache.md), [parity](parity/README.md), [replays](replay.md).
