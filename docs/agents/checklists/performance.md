# Performance

Every claim needs measured numbers; every item needs a test or metric.

## Hot paths
- **Unobserved work costs nothing:** never render, simulate, compute, load, or poll unobserved work (except visible side effects and required correctness, in cheapest form). Observation never alters results; resume without jumps or replay.
- **Zero steady-state allocations:** after warmup, assert 0 per thread across N iterations.
- **Flat scaling:** keep CPU, wakeups, and memory bounded per request/frame across `sparse`, `dense`, `worst-case`, and `boundary`.
- **No waste:** no lock, redundant copy, or full recompute/repaint without a measured reason.
- **Speculative optimizations:** gate behind a flag and verify equivalence. List checked **siblings**.

## Measuring
- Judge p95/p99 latency, lag, and max work — not the mean. Report startup and first iteration separately.
- VM/software runs are A/B evidence only; hardware claims need real hardware.
- Compare with base only with briefed metric and baseline (report units, baseline, candidate, delta, pass). Pin base/candidate SHAs and match hardware, build, settings, and warmup.
- Run changed tests twice in parallel under load; flag any `>=1 s`.

[Scouts](../roles/scout.md) only for missing facts (never project names/internal paths). [SOTA audit](sota-audit.md) only on user-requested optimization.

## Lock-in & regression protection
1. **Executable guards:** CI tests for allocations, I/O, work/copy counts, flat scaling, and lock-free paths; warm-runner A/B benchmarks when locked hot paths change.
2. **`docs/architecture/performance-invariants.md`:** `ID / file:line | Technique & why | Measured gain | Guard test / baseline`.
3. **Inline `PERF:` marker:** names invariant ID and guard test.

To change a locked optimization, flag it in the brief, keep guards green (or get `lead`/user approval with an equal-or-better measured replacement), and update the invariants doc.
