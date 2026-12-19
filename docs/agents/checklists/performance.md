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

For broad or pipeline/multi-subsystem optimization, run the [Pre-optimization SOTA audit](sota-audit.md) first.
