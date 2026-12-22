# Compared with similar tools

jcodemunch-mcp 1.108.560, run as a black box without network, on public repositories. Its source was not read. Sizes are bytes of one answer.

| Question | jcodemunch | `bin/agent` |
|---|---|---|
| Sent with every request | 5,093 (6 tools, instructions) | 0: runs through the shell |
| Class `Environment` (jinja2) | 15,253 | 1,761 |
| Class `Context` (click) | 9,041 | 3,513 |
| Class `LRUCache` (jinja2) | 1,745 | 1,517 |
| Function `do_truncate` (jinja2) | 2,131 | 1,721 |
| Outline of `loaders.py` (jinja2) | 11,210 | 841 |
| Callers of `markup_join` (jinja2) | 1,263 | 317 |
| Class `ChoiceLoader` (jinja2) | **1,388** (outline) | 1,624 (full source) |

**Finding code from a description:** 60 queries on click, jinja2 and requests, ten results each.

| | First result right | In the first five | Bytes per query |
|---|---|---|---|
| jcodemunch | **30** | 45 | about 2,290 |
| `bin/agent` | 28 | 45 | about 1,530 |
| `bin/agent` before | 17 | 40 | about 1,610 |

Ranking was tuned on click; one rule for joined names followed misses on jinja2.

## What agents did

In 8 blind Haiku runs with jcodemunch indexed and described in the prompt, no agent called it: all used `grep`, `sed` and `awk`. In 16 matching runs `bin/agent` was opened once. So the plugin improves the native commands too: [request cost](request-cost.md).

## Taken from others, written anew

- jcodemunch: long classes as member signatures; ranking by name, signature and text.
- jmunch-mcp: large results as a summary plus a handle. The host already saves the full text, so a cut result now names the odd lines it hides.
- srcwalk and codegraph studies: fewer round trips save more than shorter answers, and verbose graph output costs more on larger models.

Not taken: MCP servers and proxies (schemas in every request), embeddings (network or a model), and compact encodings that need a legend.

## Published by others, not measured here

Cost change per study (plus: dearer), [collected here](https://cc.bruniaux.com/token-savings):

- RTK +13%, +7.2%, +7.1%, −0.5%, −9%. Context Mode +72%, +33%.
- Headroom +52.8%, +44%, +32%, −2.8%, −4%. graphify +1%, −3.3%. Caveman −0.4% to −19%.
- One study each: LSP −13%, claude-token-efficient −11.6%, code-review-graph −8.5%, CodeGraph −7.6%, squeez −6.9%.

None found for Serena. [RTK's rules on our runs](tried.md).
