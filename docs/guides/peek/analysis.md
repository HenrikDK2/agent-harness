# Code analysis

[Inventory](parity.md). Graph evidence is advisory.

| Upstream capability | Peek equivalent | Verification | Status |
|---|---|---|---|
| find_importers find_references check_references | importers, refs | graph; resolve aliases | Partial: name matches |
| get_class_hierarchy find_implementations get_related_symbols get_call_hierarchy | hierarchy, implementations, related, callers/callees | graph; verify transitive dispatch | Partial: direct syntax |
| get_dependency_graph get_dependency_cycles get_coupling_metrics | deps, cycles, coupling | graph; compare same-stem modules | Partial: stem matching |
| get_blast_radius get_impact_preview check_rename_safe check_delete_safe check_edit_safe | impact | graph; prove unresolved dynamic calls stay unknown | Partial: no safety verdict |
| get_symbol_diff get_changed_symbols | diff | diff; test cross-file moves with edits | Partial: Git moves and simple renames |
| get_endpoint_impact get_signal_chains | endpoints | graph; follow route through template and service | Partial: no handler resolver |
| get_churn_rate get_hotspots | churn, hotspots | graph; rank equal-churn files by branches | Partial: bounded file history |
| get_symbol_importance find_dead_code get_dead_code_v2 get_untested_symbols | importance, dead | graph; verify reachability from tests | Partial: call counts only |
| get_symbol_complexity get_extraction_candidates plan_refactoring find_similar_symbols search_ast get_decorator_census | none | match equivalent functions, decorators and extraction boundaries | Open: no structural matcher |
| get_architecture_metrics get_layer_violations get_tectonic_map get_project_intel render_diagram | deps | detect forbidden edges and render clusters | Open: no layering model |
| get_cross_repo_map get_group_contracts get_parity_map | none | trace producer to second repo | Open: isolated manifests |
| get_symbol_provenance get_file_risk get_pr_risk_profile get_delivery_metrics get_repo_health diff_health_radar | diff, churn | attribute breaking change and risk delta | Open: no provenance model |
| import_runtime_signal get_runtime_coverage find_hot_paths find_unused_paths | none | correlate pinned runtime sample with declarations | Open: no trace importer |
