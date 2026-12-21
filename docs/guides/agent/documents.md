# Document retrieval

[Inventory](parity.md). Titles: `--field name`.

| Upstream capability | Native equivalent | Enforcement | Test | Status |
|---|---|---|---|---|
| index_local doc_index_repo delete_index verify_index | index refresh/invalidate/status | hash | freshness, renditions; rebuild corrupt parses preserving notes | Partial: no cross-manifest repair |
| doc_list_repos doc_resolve_repo get_index_overview get_watch_status | list, resolve, status, index watch-status | manifest lock | watch, analysis; resolve aliases across roots | Partial: polling per local scope; no aliases |
| get_doc list_docs count_sections get_wiki_stats | docs, toc, range, overview | page | analysis; reconcile counts with skipped documents | Partial: totals count parsed sections only |
| get_toc get_toc_tree get_document_outline get_section_path | toc --nested | occurrence IDs | structure; resolve distinct explicit anchors on duplicate headings | Partial: generated paths lack explicit anchor identity |
| search_sections search_titles | section, section --field name | scope | structure, lazy_pinned_discovery | Tested Markdown |
| get_section get_sections get_section_descendants | section, get --subtree | IDs | agent, structure | Tested Markdown |
| describe_section get_section_context section_neighbors | section --neighbors | file order | agent; skip children when requesting the next sibling | Partial: adjacency ignores parent identity |
| get_section_excerpt get_section_excerpts get_section_summary get_section_summaries | section --preview, get | cap | structure; preserve late caveats across summaries | Partial: excerpts lack fact selection |
| Markdown/MDX, plain text | sections or intro | fence tracking | structure; keep headings inside JSX list examples out of the TOC | Partial: no JSX parser |
| RST, AsciiDoc, Org, HTML | sections | heuristic | formats; recover multiline HTML headings and nested directives | Partial: heading patterns lack block and DOM parsing |
| Jupyter, JSON | cells, keys | physical lines | formats; return one minified cell without its neighbor | Partial: shared lines lack per-cell byte offsets |
| OpenAPI YAML | indentation | heuristic | formats; expand folded descriptions and follow local schema refs | Partial: no YAML node or reference resolver |
| XML/SVG/XHTML, JSONC, Godot | toc, get | syntax patterns | renditions; isolate inline siblings and escaped comments | Partial: physical line granularity; no complete grammar |
| PDF, DOCX, PPTX, EPUB, scanned pages | toc, get | cached rendition, partial warning | pdf, renditions; compare scanned pages, slide and spine order | Partial: Poppler and XML text omit OCR, layout and explicit reading order |
