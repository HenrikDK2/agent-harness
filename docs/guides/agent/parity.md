# bin/agent parity — open

Independent implementation. Baseline `34a16f73a9a71d95f500768188f277b90a1597f4`. No upstream runtime.

## Pinned sources

- jCodeMunch [`3b9af7f`](https://github.com/jgravelle/jcodemunch-mcp/tree/3b9af7f377bdc9b1ea2e3e6d2900bb56d9cd778e): README, USER_GUIDE, SPEC, CAPABILITIES.
- jDocMunch [`144a4ba`](https://github.com/jgravelle/jdocmunch-mcp/tree/144a4ba11e7462b887b90aba33cbe4c9a72246ed): README, USER_GUIDE, SPEC.
- [Tool inventories](https://github.com/jgravelle/jcodemunch-mcp/tree/3b9af7f377bdc9b1ea2e3e6d2900bb56d9cd778e/benchmarks/description_smells): `jcm_tools_full.json` (91), `jdoc_tools.json` (64). These are published snapshots, not live server discovery. `tests/agent.py` checks the sorted name digests offline.

## Tables

[Code retrieval](code.md) · [Analysis](analysis.md) · [Documents](documents.md) · [Document analysis](doc-analysis.md) · [RTK, Context Mode, Tool Search](workflows.md)

Each row names the equivalent, evidence or required acceptance test, and any blocker. “Tested” covers the named scope only. Partial and open rows require the listed check before closure. Test labels refer to `test_*` in [consumer tests](../../../tests/agent.py).

| Upstream capability | Native equivalent | Enforcement | Test | Status |
|---|---|---|---|---|
| Explicit Git source | `--repo DIR --sha SHA` | local commits | freshness | Local only; acquisition external |
| Compact output | CLI, paged IDs | byte cap | structure; compare total prompts | Partial: no tokenizer |
| Evidence receipts | hashes, log | digest | replay cited source after rename | Partial: no source receipts |
| Compiler evidence, SCIP | Python AST, Rust syntax | labels | compare dispatch to compiler | Open: no importer |
| Release comparison | diff, status | parser version | compare parser releases | Partial: no release metadata |
| End-to-end savings | [historical](anima.md), [matched replay](../../../tests/audit_replay.py) | none | paired accepted runs including retries | Open: no paired model traces |
