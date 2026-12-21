# Code retrieval

[Inventory](parity.md). Commands use `bin/agent`.

| Upstream capability | Native equivalent | Enforcement | Test | Status |
|---|---|---|---|---|
| index_folder index_file index_repo invalidate_cache | index refresh/invalidate | Git scope | freshness, scope | Tested locally |
| list_repos list_workspaces resolve_repo | list, resolve | manifest key | analysis; resolve two aliases at one SHA | Partial: absolute roots only |
| index_dependency get_watch_status | index watch, watch-status | scope lock | watch; switch two vendored versions | Partial: Git-visible sources only; no dependency resolver |
| get_file_tree get_repo_outline get_repo_map get_file_outline | tree --nested, entries, symbols | paging | analysis; reconcile multi-package exports | Partial: folder structure lacks package semantics |
| get_file_content get_symbol_source | range, symbol | hash, ambiguity | agent, pinned_physical_lines | Tested Python/Rust |
| search_symbols search_text | symbol, text | scope | graph; select overload by type | Partial: lexical, untyped |
| suggest_queries suggest_corrections | --fuzzy | low-confidence | graph; correct typos, reject unrelated input | Partial: no reformulation corpus |
| search_columns | columns | heuristic | graph; trace aliases through joins | Partial: lacks SQL resolver |
| get_context_bundle get_ranked_context plan_turn assemble_task_context | context, plan, bundle | byte cap | agent; fit definition and failing test together | Partial: no multi-intent classifier |
| summarize_repo test_summarizer digest winnow_symbols | overview, entries | page | analysis; compare selected declarations to gold set | Partial: counts and signatures lack behavior summaries |
| get_session_context get_session_snapshot register_edit finalize_handoff | note, snapshot, log resume | freshness | session, surface compact; transfer edits between roles | Partial: notes require explicit handoff |
| audit_agent_config | audit | exact repeats | formats; distinguish paraphrased rules from exceptions | Partial: exact matching misses semantic duplicates |
| get_session_stats analyze_perf | stats, log list --kind profile | session | archive_pages; reconcile totals including retried requests | Partial: no provider request IDs for retry attribution |
| embed_repo check_embedding_drift tune_weights | none | offline | detect model change and beat lexical including indexing | Open: no pinned encoder or relevance set |
| set_tool_tier announce_model jcodemunch_guide | help, tools load | role hook | surface discovery; switch providers and compare tiers | Partial: no model negotiation |
| get_redaction_log | none | private cache | exclude a seeded secret and report only location and reason | Open: no configured redaction policy or exclusion log |
