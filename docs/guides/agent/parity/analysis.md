# Code analysis

[Inventory](README.md). Advisory results.

| Upstream capability | Native equivalent | Enforcement | Test | Status |
|---|---|---|---|---|
| find_importers find_references check_references | importers, refs --evidence | hash + SHA for TS | graph, compiler; resolve overloaded methods | Partial: local TS alias test only; other references lexical |
| get_class_hierarchy find_implementations get_related_symbols get_call_hierarchy | hierarchy, implementations, related, callers/callees | bounded depth | graph; resolve overrides through an interface | Partial: syntax lacks receiver types for virtual dispatch |
| get_dependency_graph get_dependency_cycles get_coupling_metrics | deps, cycles, coupling | scope | graph; exclude false cycles between same-stem modules | Partial: stem matching loses package identity |
| get_blast_radius get_impact_preview check_rename_safe check_delete_safe check_edit_safe | impact | advisory | graph; flag a broken import and keep dynamic calls unknown | Partial: incomplete reference graph prevents safety verdicts |
| get_symbol_diff get_changed_symbols | diff | exact commits | diff; match a moved and edited function while excluding a clone | Partial: simple rename detection lacks persistent symbol identity |
| get_endpoint_impact get_signal_chains | endpoints | heuristics | graph; follow route to service and signal to handler | Partial: patterns lack framework registration data |
| get_churn_rate get_hotspots | churn, hotspots | 100 commits | graph; rank ties by complexity | Partial: frequency ignores complexity changes across revisions |
| get_symbol_importance find_dead_code get_dead_code_v2 get_untested_symbols | importance, dead | advisory | graph; distinguish test-only, production and unreachable callers | Partial: reference counts lack test roots and dynamic reachability |
| get_symbol_complexity get_extraction_candidates plan_refactoring find_similar_symbols search_ast get_decorator_census | complexity, ast NODE | Python syntax | analysis; rename locals and verify safe extraction boundaries | Partial: exact AST bodies and branch counts lack data flow |
| get_architecture_metrics get_layer_violations get_tectonic_map get_project_intel render_diagram | overview, layers FROM:TO | heuristic DOT | analysis; resolve duplicate modules and cluster edges | Partial: stem graph lacks package resolution |
| get_cross_repo_map get_group_contracts get_parity_map | cross DIR | peer freshness | analysis; distinguish versioned producers | Partial: name joins lack contract identity |
| get_symbol_provenance get_file_risk get_pr_risk_profile get_delivery_metrics get_repo_health diff_health_radar | provenance ID, diff, churn | pinned blame | analysis; compare risk to known regression commits | Partial: declaration blame only; no calibrated outcomes or delivery data |
| import_runtime_signal get_runtime_coverage find_hot_paths find_unused_paths | runtime --evidence | SHA, hashes, exact lines | analysis; distinguish unobserved and zero-hit paths | Partial: observed hit totals lack instrumentation scope and path sequences |
