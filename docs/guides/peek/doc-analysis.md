# Document analysis

[Inventory](parity.md). Open checks are pending.

| Upstream capability | Native equivalent | Enforcement | Test | Status |
|---|---|---|---|---|
| get_backlinks get_broken_links get_orphan_sections | backlinks, broken, orphans | inline links | formats; reference links | Partial: Markdown |
| get_section_blast_radius check_section_delete_safe | backlinks | advisory | follow nested references | Partial: no transitive check |
| get_recent_changes get_section_diff get_stale_pages | diff, churn | commit | edited heading, unchanged children | Partial: no age policy |
| find_endpoint list_endpoints_by_tag find_operations_using_schema get_schema_graph | endpoints, text | heuristic | resolve shared schema | Partial: no graph |
| get_related_sections find_similar_sections get_tutorial_path | search, context | lexical | rank prerequisites first | Partial: no prerequisites |
| lookup_term list_terms get_all_roles get_all_tags | text | none | enumerate glossary aliases | Open: no taxonomy |
| get_doc_coverage get_undocumented_symbols find_code_examples link_code_to_symbols | text, refs | none | bind examples to exact symbols | Open: no joins |
| resolve_related_code_repos list_repo_groups define_repo_group | list | isolated | disambiguate related versions | Open: no groups |
| get_doc_health doc_health_radar diff_doc_health_radar get_doc_pr_risk_profile | broken, diff | none | rank regressions across revisions | Open: no scoring |
| get_session_stats analyze_perf finalize_handoff | stats, snapshot, profile | explicit | confirm token totals after resume | Partial: no paired traces |
| tune_weights check_embedding_drift | lexical | offline | improve accepted answers including index | Open: unproved |
| jdocmunch_guide | help | CLI | measure first use | Partial: no host onboarding |
