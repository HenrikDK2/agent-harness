# Document analysis

[Inventory](parity.md). Acceptance checks in open rows are pending.

| Upstream capability | Peek equivalent | Verification | Status |
|---|---|---|---|
| get_backlinks get_broken_links get_orphan_sections | backlinks, broken, orphans | formats; compare relative reference links | Partial: inline Markdown only |
| get_section_blast_radius check_section_delete_safe | backlinks | follow nested references and ambiguous anchors | Partial: no transitive safety checks |
| get_recent_changes get_section_diff get_stale_pages | diff, churn | compare edited heading and unchanged descendants | Partial: no age policy |
| find_endpoint list_endpoints_by_tag find_operations_using_schema get_schema_graph | endpoints, text | resolve shared schema across operations | Partial: no schema graph |
| get_related_sections find_similar_sections get_tutorial_path | search, context | rank prerequisites before advanced examples | Partial: no prerequisite graph |
| lookup_term list_terms get_all_roles get_all_tags | text | enumerate glossary aliases and roles | Open: no taxonomy |
| get_doc_coverage get_undocumented_symbols find_code_examples link_code_to_symbols | text, refs | bind fenced examples to exact symbols | Open: no code/document joins |
| resolve_related_code_repos list_repo_groups define_repo_group | list | disambiguate versions in related checkouts | Open: no groups |
| get_doc_health doc_health_radar diff_doc_health_radar get_doc_pr_risk_profile | broken, diff | rank regressions across revisions | Open: no scoring model |
| get_session_stats analyze_perf finalize_handoff | stats, snapshot, Anima replay | verify delivered bytes and token totals after resume | Partial: no model trace |
| tune_weights check_embedding_drift | lexical only | improve accepted answers after local indexing cost | Open: no measured gain |
| jdocmunch_guide | help | measure discovery cost on first use | Partial: no host onboarding |
