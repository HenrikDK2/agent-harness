# Code analysis

[Inventory](parity.md). Graph evidence is advisory.

| Upstream capability | Native equivalent | Enforcement | Test | Status |
|---|---|---|---|---|
| find_importers find_references check_references | importers, refs | heuristic | graph; aliases | Partial: name matches |
| get_class_hierarchy find_implementations get_related_symbols get_call_hierarchy | hierarchy, implementations, related, callers/callees | bounded depth | graph; virtual dispatch | Partial: syntax |
| get_dependency_graph get_dependency_cycles get_coupling_metrics | deps, cycles, coupling | scope | graph; same-stem modules | Partial: stem matching |
| get_blast_radius get_impact_preview check_rename_safe check_delete_safe check_edit_safe | impact | advisory | graph; dynamic calls stay unknown | Partial: no verdict |
| get_symbol_diff get_changed_symbols | diff | exact commits | diff; edited moves | Partial: simple renames |
| get_endpoint_impact get_signal_chains | endpoints | heuristics | graph; follow route to service | Partial: no resolver |
| get_churn_rate get_hotspots | churn, hotspots | 100 commits | graph; rank ties by complexity | Partial: frequency |
| get_symbol_importance find_dead_code get_dead_code_v2 get_untested_symbols | importance, dead | advisory | graph; test reachability | Partial: counts |
| get_symbol_complexity get_extraction_candidates plan_refactoring find_similar_symbols search_ast get_decorator_census | none | none | match equivalent functions, decorators and extraction boundaries | Open: no matcher |
| get_architecture_metrics get_layer_violations get_tectonic_map get_project_intel render_diagram | deps | none | find forbidden edges and render clusters | Open: no layers |
| get_cross_repo_map get_group_contracts get_parity_map | none | isolated | trace producer across repos | Open: no joins |
| get_symbol_provenance get_file_risk get_pr_risk_profile get_delivery_metrics get_repo_health diff_health_radar | diff, churn | none | attribute risk delta | Open: no provenance |
| import_runtime_signal get_runtime_coverage find_hot_paths find_unused_paths | none | none | join runtime samples to definitions | Open: no trace importer |
