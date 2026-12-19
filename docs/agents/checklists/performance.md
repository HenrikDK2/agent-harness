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

Workers do deep online research on hot paths (per-frame/tick/entity/request, shader, solver, I/O/cache) before editing; run the [SOTA audit](sota-audit.md) only on user-requested optimization.

## Lock-in & regression protection

Prevent later edits from silently undoing accepted optimizations with three layers:

1. **Executable guards:** deterministic counter/structural tests in CI (allocations, I/O/syscall/work/copy counts, flat scaling, lock-free path) plus warm-runner A/B benchmarks (`base` vs. `candidate`) when a locked hot path changes.
2. **Invariants doc (`docs/architecture/performance-invariants.md`):** table with columns `ID / file:line | Technique & why | Measured gain | Guard test / baseline`.
3. **Inline `PERF:` comment:** short greppable marker at the optimized code pointing to the invariant ID and guard test (e.g. `// PERF: P-01 — zero-alloc scratch reuse; see guard test ...`).

**Change rule:** preserve locked optimizations by default. Modifying or removing one requires flagging it in the brief/`bin/branch contract`, keeping guard tests green (or explicit `lead`/user approval with a measured equal-or-better replacement), and updating `docs/architecture/performance-invariants.md` in the same change.
