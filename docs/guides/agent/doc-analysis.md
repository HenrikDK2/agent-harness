# Document analysis

[Inventory](parity.md). Open checks are pending.

| Upstream capability | Native equivalent | Enforcement | Test | Status |
|---|---|---|---|---|
| get_backlinks get_broken_links get_orphan_sections | backlinks, broken, orphans | Markdown links | formats, analysis; resolve HTML anchors | Partial: no cross-format anchor model |
| get_section_blast_radius check_section_delete_safe | doc-impact ID | advisory | analysis; check generated anchors before deletion | Partial: transitive Markdown references only; no safety verdict |
| get_recent_changes get_section_diff get_stale_pages | diff, churn | commit | expire an old child while preserving the edited parent | Partial: no per-section age policy for staleness |
| find_endpoint list_endpoints_by_tag find_operations_using_schema get_schema_graph | endpoints, text | heuristic | enumerate tagged operations sharing a referenced schema | Partial: text matching lacks a resolved schema graph |
| get_related_sections find_similar_sections get_tutorial_path | search, context | lexical | rank a prerequisite before a higher-scoring advanced example | Partial: lexical similarity lacks prerequisite edges |
| lookup_term list_terms get_all_roles get_all_tags | taxonomy | heuristic | analysis; enumerate glossary aliases | Partial: simple fields and definition lists lack alias resolution |
| get_doc_coverage get_undocumented_symbols find_code_examples link_code_to_symbols | coverage | unique mentions | analysis; bind fenced examples with overloaded names | Partial: lexical mentions lack compiler evidence |
| resolve_related_code_repos list_repo_groups define_repo_group | list, cross | explicit peer | disambiguate related versions | Open: no persistent groups or document-to-peer binding |
| get_doc_health doc_health_radar diff_doc_health_radar get_doc_pr_risk_profile | broken, diff | none | rank a broken public entry point above a spelling edit | Open: no labeled regressions for calibrating risk scores |
| get_session_stats analyze_perf finalize_handoff | stats, snapshot, profile | explicit | confirm token totals after resume | Partial: no paired traces |
| tune_weights check_embedding_drift | none | offline | detect encoder drift and improve accepted answers including index | Open: no pinned encoder or labeled corpus |
| jdocmunch_guide | help | CLI | retrieve a nested section in a new host session from guidance alone | Partial: static CLI help lacks host-specific onboarding |
