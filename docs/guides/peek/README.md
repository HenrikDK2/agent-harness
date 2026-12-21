# Peek

For one lookup, use `bin/peek find PATTERN [PATH]`, `outline FILE` or `read FILE START-END`. No index needed.

## Repeated questions

In a Git checkout with Python 3.10+ and SQLite, start with a small directory:

```sh
bin/peek index src
bin/peek search render --scope src --preview
bin/peek callers render --scope src
bin/peek refresh src/render.py --scope src
```

Omit `src` and `--scope src` for a whole checkout. `--repo DIR` selects another local checkout. `--path` narrows results inside an index. See `bin/peek help`.

- Browse `tree`, `entries`, `symbols`, `docs`, `toc --nested`. Page with `--limit` and `--offset`.
- Try `plan 'task'`, `search WORD --fuzzy`, `text PHRASE`, or `refs NAME`. Filter by `--field`, `--kind`, `--lang`. An absent match applies only to searched content.
- `get ID...` returns definitions or sections; add `--subtree` for descendants. `context ID...` and `pack 'task'` add evidence. `--budget 2000` caps the **entire** response in UTF-8 bytes.
- `range FILE START-END --hash SHA256` checks the digest from `status`. `refresh` reconciles changes. Use `list`, `resolve`, `invalidate` to manage manifests.

## Review

Index both local commits with `index --sha FULL_SHA`. Run `diff BASE_SHA --sha HEAD_SHA --callers`; add `--source` for bodies. Use pinned Git diffs for final review. `impact NAME --depth 2` gives leads, never clearance to remove code.

## Resume

Pass `--session NAME` on each query (`auto` uses `OPENCODE_SESSION_ID`). Use `note --focus TASK --fact EVIDENCE --edit PATH --next STEP`, then `snapshot` before compaction. Save its output in the handoff. Snapshot resets duplicate suppression. Use `--repeat` to reread and `stats` to see suppressed calls.

[Limits and enforcement](limits.md) · [Parity tracker](parity.md) · [Benchmark](anima.md)
