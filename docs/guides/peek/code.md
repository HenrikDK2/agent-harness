# Code retrieval

[Inventory](parity.md). Commands below use `bin/peek`.

| Upstream capability | Peek equivalent | Verification | Status |
|---|---|---|---|
| index_folder index_file index_repo invalidate_cache | index, refresh, invalidate | freshness, scope | Tested locally |
| list_repos list_workspaces resolve_repo | list, resolve | distinguish two roots at one SHA | Partial: no workspace aliases |
| index_dependency get_watch_status | explicit refresh | change vendored version; report watch state | Open: no registry/watcher |
| get_file_tree get_repo_outline get_repo_map get_file_outline | tree, entries, symbols | structure, graph; compare nested directories | Partial: flat paths, heuristic adapters |
| get_file_content get_symbol_source | range, get | structure, freshness | Tested Python |
| search_symbols search_text | search, text | graph; verify body-only hits and overloads | Partial: lexical ranking |
| suggest_queries suggest_corrections | search --fuzzy | typo and absent-query suggestions | Partial: no feedback model |
| search_columns | columns | graph; verify joins and aliases | Partial: line patterns |
| get_context_bundle get_ranked_context plan_turn assemble_task_context | context, plan, pack | graph; test multi-intent ordering | Partial: no intent classifier |
| summarize_repo test_summarizer digest winnow_symbols | entries, signatures | compare summary coverage against full declarations | Partial: no semantic summaries |
| get_session_context get_session_snapshot register_edit finalize_handoff | note, snapshot | session; replay automatic compaction | Partial: explicit handoff |
| audit_agent_config | audit | formats; compare paraphrases | Partial: exact repeats |
| get_session_stats analyze_perf | stats, Anima replay | session; include host costs and retries | Partial: no attributed model traces |
| embed_repo check_embedding_drift tune_weights | lexical only | beat lexical locally including index cost | Open: no measured gain |
| set_tool_tier announce_model jcodemunch_guide | help | measure schema overhead across hosts | Partial: no model negotiation |
| get_redaction_log | none | verify secret exclusions and reasons | Open: no redactor |
