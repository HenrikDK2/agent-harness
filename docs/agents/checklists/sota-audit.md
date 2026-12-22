# Pre-optimization SOTA audit

Run **only when the user asks for optimization** (broad, area, or pipeline/multi-subsystem). For routine hot-path work, workers do deep online research on the best techniques for that domain (primary sources, docs, papers, peer implementations) before editing, without this audit.

Searches name the exact domain or subsystem (e.g., water, lighting, pathfinding), never project names, capture numbers, personal details or internal paths.

- **Dispatch first:** spawn one read-only auditor (`worker`, `band: 4 (sota-audit)`, `#xhigh`) in parallel with profiling analysis, before grouping or launching writers.
- **Phase 1 — Deep online research (before reading repo code):** search current primary sources, papers, kernel/driver/runtime docs and leading peer implementations for unused techniques across RAM, CPU, GPU/VRAM, I/O and latency.
- **Phase 2 — Codebase audit (read-only):** compare existing solutions against Phase 1 techniques and profiling data.
- **Output to `lead`:** (1) techniques already implemented well (skip); (2) missing/suboptimal techniques grouped by Latency, CPU, GPU/VRAM, and RAM/I/O, each with `file:line`, current vs. SOTA approach, expected impact, risk/invariants, and proving check.
- **Gate:** `lead` folds findings into grouping, design contracts and non-overlapping worker briefs before dispatching writers.
- **Lock-in (after landing):** lock accepted optimizations with the three layers in [performance.md](performance.md#lock-in--regression-protection).
- **Rounds (default):** repeat measured rounds until a **full scoped pass finds no safe, measurable improvement above noise** (or the user says stop). Re-profile after each landed round; revert unsupported or regressing changes. Round 1 runs full online research + profiling; later rounds research again only for a new bottleneck or subsystem.
