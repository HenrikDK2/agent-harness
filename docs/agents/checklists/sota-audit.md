# Pre-optimization SOTA audit

Triggers **only when the user specifically asks for optimization** (broad, area, or pipeline/multi-subsystem). For routine hot-path work, workers automatically do deep online research (primary sources, docs, papers, peer implementations) on the best optimization techniques for that domain (e.g., water, lighting, pathfinding; no project names or internal paths) before editing instead of running this full audit.

- **Dispatch first:** when triggered, spawn one read-only Band 3 auditor (`worker-big` tier, `#xhigh` effort by default) in parallel with profiling analysis before grouping or launching writers.
- **Phase 1 — Deep online research (before reading repo code):** search current primary sources, papers, kernel/driver/runtime docs, and leading peer implementations for unused techniques across RAM, CPU, GPU/VRAM, I/O, and latency. Target that exact domain/subsystem (e.g., water, lighting, pathfinding), while omitting project names, capture numbers, personal details, or internal paths.
- **Phase 2 — Codebase audit (read-only):** compare existing solutions against Phase 1 techniques and profiling data.
- **Output to `lead`:** (1) techniques already implemented well (skip); (2) missing/suboptimal techniques grouped by Latency, CPU, GPU/VRAM, and RAM/I/O, each with `file:line`, current vs. SOTA approach, expected impact, risk/invariants, and proving check.
- **Gate:** `lead` folds findings into grouping, design contracts, and non-overlapping worker briefs before dispatching writers.
- **Lock-in (after landing):** lock accepted optimizations via the three layers in [performance.md](performance.md) (`docs/architecture/performance-invariants.md`, inline `PERF:` markers, and deterministic guard tests).
- **Iterative rounds (default):** assume repeated measured rounds until a **full scoped pass finds no safe, measurable improvement above noise** (or the user says stop). Re-profile after each landed round; revert unsupported or regressing changes. Round 1 runs full SOTA online research + profiling; Round 2+ re-runs online research only when a new bottleneck or subsystem emerges.
