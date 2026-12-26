# Performance

Every claim needs measured numbers; every item needs a test or metric.

## Hot paths

- **Unobserved work costs nothing:** never render, simulate, compute, load or poll what nobody can see, hear or otherwise observe. Exceptions: visible side effects (shadows, reflections) and results that must stay correct, in their cheapest correct form. Observation never changes results; resume without jumps or replay.
- **Zero steady-state allocations:** after warmup, count per thread and assert 0 across N iterations.
- **Flat scaling:** CPU, wakeups and memory per request/frame stay bounded as size grows. Test `sparse`, `dense`, `worst-case`, `boundary`.
- **No waste:** no lock, redundant copy, or full recompute/repaint without a measured reason.
- **Speculative optimizations:** gate behind a flag; verify equivalence.
- **Siblings:** list the other hot paths you checked.

## Measuring

- Judge p95/p99 latency, lag and maximum work, not the mean.
- Report startup and first iteration separately.
- VM/software numbers are A/B evidence only; real-hardware claims need real hardware.
- Compare with base only when the brief gives metric and baseline. Report units, baseline, candidate, delta, pass.
- Run changed tests twice in parallel under load; flag any `>=1 s`.

[Scouts](../roles/scout.md) only for missing facts, without project names or internal paths. [SOTA audit](sota-audit.md) only for user-requested optimization.

## Lock-in & regression protection

1. **Executable guards:** CI tests for allocations, I/O, work and copy counts, flat scaling and lock-free paths; warm-runner A/B benchmarks when locked hot paths change.
2. **`docs/architecture/performance-invariants.md`:** `ID / file:line | Technique & why | Measured gain | Guard test / baseline`.
3. **Inline `PERF:` marker:** names the invariant ID and guard test.

Preserve locked optimizations. To change one, flag it in the brief/`bin/agent branch contract`, keep guards green (or get `lead`/user approval with an equal-or-better measured replacement), and update the invariants doc.
