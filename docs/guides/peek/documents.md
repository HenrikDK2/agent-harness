# Document retrieval

[Inventory](parity.md). Bodies are opt-in.

| Upstream capability | Peek equivalent | Verification | Status |
|---|---|---|---|
| index_local doc_index_repo delete_index verify_index | index, invalidate, status | freshness; exercise manifest corruption | Partial: no repair |
| doc_list_repos doc_resolve_repo get_index_overview get_watch_status | list, resolve, status | session; distinguish stale worktrees | Partial: no watcher or legacy reconciliation |
| get_doc list_docs count_sections get_wiki_stats | docs, toc, range | compare counts on paginated corpus | Partial: no aggregate counts |
| get_toc get_toc_tree get_document_outline get_section_path | toc, --nested | structure; test explicit anchors | Partial: occurrence IDs |
| search_sections search_titles | search --kind section, --field name | structure, Anima | Tested Markdown |
| get_section get_sections get_section_descendants | get, --subtree | structure, graph | Tested Markdown |
| describe_section get_section_context section_neighbors | context | verify siblings and ancestry with duplicate names | Partial: no neighbor selector |
| get_section_excerpt get_section_excerpts get_section_summary get_section_summaries | search --preview | structure; batch summaries by ID | Partial: literal snippets |
| Markdown/MDX, plain text | sections or intro | structure; test embedded JSX and lists | Partial: no JSX parser |
| RST, AsciiDoc, Org, HTML | sections | formats; test literal blocks and multiline tags | Partial: simple headings |
| Jupyter, JSON | cells, top-level keys | formats; isolate minified adjacent cells | Partial: shared physical lines |
| OpenAPI YAML | indentation paths | formats; test refs and folded strings | Partial: no YAML resolver |
| XML/SVG/XHTML, JSONC, Godot | text | recover nested elements, comments and nodes | Open: no structural adapters |
| PDF, DOCX, PPTX, EPUB, scanned pages | none | recover pages/slides/headings offline with bounded OCR | Open: no extractors |
