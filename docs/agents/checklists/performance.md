# Performance

Claims require measured numbers from your project's profiler or benchmark suite. Every item needs a test or recorded metric.

- **Zero steady-state allocations.** Count per thread after warmup on hot loops and event/request paths. *Test:* run N iterations/events -> assert 0 unexpected allocations.
- **Worst, not average.** Judge p95/p99 latency, lag, and max work count across N iterations/events, not just mean.
- **Flat scaling.** Per-request/per-frame CPU, wakeups, and memory stay bounded as active entities or input size grow. *Test:* compare counts at small vs large sizes.
- **Simulated vs real hardware.** Software-rendered or cloud VM numbers are A/B evidence only; never claim production hardware absolutes without a real hardware measurement.
- **Locks and copies.** No hot-path lock, redundant buffer copy, or full recompute/repaint without a measured reason.
- **Opt switches.** Guard speculative optimizations behind a flag, verify output equivalence, and confirm before/after against `origin/<base-branch>`.
- **Separate cold start.** Report startup / first iteration separately from steady state.
- **Parallel timing.** Run changed tests twice in parallel under load; list any >=1 s.

**Siblings:** list every other per-request, per-frame, or per-event hot path checked.

## Pre-optimization SOTA audit
Mandatory for broad or pipeline/multi-subsystem optimization (skip only for single-function micro-fixes with an already-proven bottleneck).
- **Dispatch first:** spawn one read-only Band 3 auditor (`worker-big` tier) in parallel with profiling analysis before grouping or launching writers.
- **Phase 1 — Online research (before reading repo code):** search current primary sources, kernel/driver docs, and leading peer implementations for unused techniques across RAM, CPU, GPU/VRAM, I/O, and latency. Keep queries strictly generic (zero project names, capture numbers, personal details, or internal paths).
- **Phase 2 — Codebase audit (read-only):** compare existing solutions against Phase 1 techniques and profiling data.
- **Output to `lead`:** (1) techniques already implemented well (skip); (2) missing/suboptimal techniques grouped by Latency, CPU, GPU/VRAM, and RAM/I/O, each with `file:line`, current vs. SOTA approach, expected impact, risk/invariants, and proving check.
- **Gate:** `lead` folds findings into grouping, design contracts, and non-overlapping worker briefs before dispatching writers.
