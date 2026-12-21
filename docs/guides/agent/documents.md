# Document retrieval

[Inventory](parity.md). Ranking searches bodies by default. Use `--field name` for titles.

| Upstream capability | Native equivalent | Enforcement | Test | Status |
|---|---|---|---|---|
| index_local doc_index_repo delete_index verify_index | index refresh/invalidate/status | hash | freshness; corrupt cache | Partial: no repair |
| doc_list_repos doc_resolve_repo get_index_overview get_watch_status | list, resolve, status | explicit | session; watch edits | Partial: no watcher |
| get_doc list_docs count_sections get_wiki_stats | docs, toc, range | page | compare corpus totals | Partial: no aggregates |
| get_toc get_toc_tree get_document_outline get_section_path | toc --nested | occurrence IDs | structure; explicit anchors | Partial: generated paths |
| search_sections search_titles | section, section --field name | scope | structure, lazy_pinned_discovery | Tested Markdown |
| get_section get_sections get_section_descendants | section, get --subtree | IDs | agent, structure | Tested Markdown |
| describe_section get_section_context section_neighbors | section --neighbors | file order | agent; compare siblings | Partial: adjacent only |
| get_section_excerpt get_section_excerpts get_section_summary get_section_summaries | section --preview, get | cap | structure; summaries by ID | Partial: literal |
| Markdown/MDX, plain text | sections or intro | fence tracking | structure; JSX lists | Partial: no JSX parser |
| RST, AsciiDoc, Org, HTML | sections | heuristic | formats; multiline tags | Partial: simple headings |
| Jupyter, JSON | cells, keys | physical lines | formats; minified cells | Partial: shared lines |
| OpenAPI YAML | indentation | heuristic | formats; refs and folds | Partial: no resolver |
| XML/SVG/XHTML, JSONC, Godot | text | none | recover nested elements and comments | Open: no adapters |
| PDF, DOCX, PPTX, EPUB, scanned pages | none | skip binary | recover pages and headings offline | Open: no extractors |
