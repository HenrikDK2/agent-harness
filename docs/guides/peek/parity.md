# Peek parity — open

Independent implementation. Names below identify public capabilities; neither upstream package is installed or called.

## Pinned sources

- jCodeMunch [`3b9af7f`](https://github.com/jgravelle/jcodemunch-mcp/tree/3b9af7f377bdc9b1ea2e3e6d2900bb56d9cd778e): README, USER_GUIDE, SPEC, CAPABILITIES.
- jDocMunch [`144a4ba`](https://github.com/jgravelle/jdocmunch-mcp/tree/144a4ba11e7462b887b90aba33cbe4c9a72246ed): README, USER_GUIDE, SPEC.
- [Tool inventories](https://github.com/jgravelle/jcodemunch-mcp/tree/3b9af7f377bdc9b1ea2e3e6d2900bb56d9cd778e/benchmarks/description_smells): `jcm_tools_full.json` (91), `jdoc_tools.json` (64). These are published snapshots, not live server discovery. `tests/peek.py` checks the sorted name digests offline.

## Tables

[Code retrieval](code.md) · [Analysis](analysis.md) · [Documents](documents.md) · [Document analysis](doc-analysis.md)

Each row names the equivalent, evidence or required acceptance test, and any blocker. “Tested” covers the named scope only. Partial and open rows require the listed check before closure. Test labels refer to `test_*` in [consumer tests](../../../tests/peek.py).

| Upstream capability | Peek equivalent | Verification | Status |
|---|---|---|---|
| Explicit Git source | `--repo DIR --sha SHA` | freshness; replay two refs | Local only; remote acquisition intentionally external |
| Compact output, deferred schemas | CLI, paged IDs, byte cap | structure; compare total prompts including help | Partial: no tokenizer |
| Evidence receipts, handoff | status hash, snapshot | replay cited bytes after rename | Open: no receipt store |
| Compiler evidence, SCIP | Python AST | compare aliases and virtual calls to compiler | Open: no compiler importer |
| Release comparison, diagnostics | diff, status | compare two parser versions and causes | Partial: no release metadata |
| End-to-end savings | [Anima](anima.md) | paired accepted runs incl. retries | Open: no paired model traces |
