# Pre-optimization SOTA audit

Mandatory before implementing or optimizing any feature touching a hot path (`per-frame`, `per-tick`, `per-entity`, `per-request`, shader, solver, or I/O/cache) or any broad/pipeline/multi-subsystem optimization. Skip only for cold paths or single-function micro-fixes with an already-proven bottleneck.

- **Who runs it:** **Workers run this automatically** before editing any hot path (per-frame, per-tick, per-entity, per-request, shader, solver, or I/O/cache). For broad/pipeline/multi-subsystem optimization, `lead` also spawns one read-only Band 3 auditor (`worker-big` tier, `#xhigh` effort by default) in parallel with profiling analysis before grouping or launching writers.
- **Phase 1 — Online research (before reading repo code):** search current primary sources, kernel/driver/runtime docs, and leading peer implementations for unused techniques across RAM, CPU, GPU/VRAM, I/O, and latency. Keep queries strictly generic (zero project names, capture numbers, personal details, or internal paths).
- **Phase 2 — Codebase audit (read-only):** compare existing solutions against Phase 1 techniques and profiling data.
- **Output to `lead`:** (1) techniques already implemented well (skip); (2) missing/suboptimal techniques grouped by Latency, CPU, GPU/VRAM, and RAM/I/O, each with `file:line`, current vs. SOTA approach, expected impact, risk/invariants, and proving check.
- **Gate:** `lead` folds findings into grouping, design contracts, and non-overlapping worker briefs before dispatching writers.
- **Lock-in (after landing):** lock accepted optimizations via the three layers in [performance.md](performance.md) (`docs/architecture/performance-invariants.md`, inline `PERF:` markers, and deterministic guard tests).
