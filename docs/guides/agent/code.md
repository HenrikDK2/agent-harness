# Code retrieval

[Inventory](parity.md). Commands use `bin/agent`.

| Upstream capability | Native equivalent | Enforcement | Test | Status |
|---|---|---|---|---|
| index_folder index_file index_repo invalidate_cache | index refresh/invalidate | Git scope | freshness, scope | Tested locally |
| list_repos list_workspaces resolve_repo | list, resolve | manifest key | distinguish roots at one SHA | Partial: no aliases |
| index_dependency get_watch_status | refresh | explicit | change vendored version | Open: no watcher |
| get_file_tree get_repo_outline get_repo_map get_file_outline | tree, entries, symbols | paging | graph, nested directories | Partial: flat paths |
| get_file_content get_symbol_source | range, symbol | hash, ambiguity | agent, pinned_physical_lines | Tested Python/Rust |
| search_symbols search_text | symbol, text | scope | graph, overloads | Partial: lexical |
| suggest_queries suggest_corrections | --fuzzy | low-confidence label | graph; absent suggestions | Partial: no feedback |
| search_columns | columns | heuristic label | graph; aliases | Partial: line patterns |
| get_context_bundle get_ranked_context plan_turn assemble_task_context | context, plan, bundle | byte cap | agent; multi-intent ordering | Partial: no classifier |
| summarize_repo test_summarizer digest winnow_symbols | entries | page | compare declaration coverage | Partial: signatures |
| get_session_context get_session_snapshot register_edit finalize_handoff | note, snapshot, log resume | freshness | session; real compaction | Partial: explicit |
| audit_agent_config | audit | exact repeats | formats; paraphrases | Partial: no semantics |
| get_session_stats analyze_perf | stats, log list --kind profile | session | archive_pages; include retries | Partial: no attribution |
| embed_repo check_embedding_drift tune_weights | lexical | offline | beat lexical including indexing | Open: unproved |
| set_tool_tier announce_model jcodemunch_guide | help, static schemas | plugin | surface; provider comparison | Partial: no negotiation |
| get_redaction_log | none | private cache | verify exclusion reasons | Open: no redactor |
