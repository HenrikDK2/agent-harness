# Performance

Claims require measured profiler/benchmark numbers; every item needs a test or metric.

- **Zero steady-state allocations:** count per thread after warmup on hot paths; assert 0 unexpected allocations across N iterations.
- **Worst, not average:** judge p95/p99 latency, lag, and max work count—not just mean.
- **Flat scaling:** per-request/frame CPU, wakeups, and memory stay bounded as size grows (test `sparse`, `dense`, `worst-case`, `boundary`).
- **Simulated vs. real hardware:** VM/software numbers are A/B evidence only; never claim real-hardware absolutes without measuring real hardware.
- **Locks & copies:** no hot-path lock, redundant copy, or full recompute/repaint without measured reason.
- **Opt switches:** gate speculative opts behind a flag; verify equivalence and before/after vs. `origin/<base-branch>`.
- **Separate cold start:** report startup/first iteration separately from steady state.
- **Parallel timing:** run changed tests twice in parallel under load; flag any `>=1 s`.

**Siblings:** list other per-request/frame/event hot paths checked. **Research tiers:** **before** implementing new perf-sensitive features/hot paths, `architectural`, or non-obvious `algorithmic` work, `lead` has a [scout](../roles/scout.md) do deep online research (primary sources, competing designs; no project names or internal paths) and puts the findings in the brief; workers measure prototypes. Skip research only for strictly `mechanical` fixes (already-understood redundant work, bounds, trivial alloc removal—use deterministic op counts). Run [SOTA audit](sota-audit.md) only on user-requested optimization.

## Lock-in & regression protection
Three layers prevent silent regressions:
1. **Executable guards:** CI counter/structural tests (allocs, I/O/work/copy counts, flat scaling, lock-free path) + warm-runner A/B benchmarks when locked hot paths change.
2. **Invariants doc (`docs/architecture/performance-invariants.md`):** `ID / file:line | Technique & why | Measured gain | Guard test / baseline`.
3. **Inline `PERF:` marker:** greppable comment pointing to invariant ID + guard test.

**Change rule:** preserve locked opts by default; modifying/removing requires flagging in brief/`bin/branch contract`, green guards (or `lead`/user approval with equal-or-better measured replacement), and updating `performance-invariants.md`.
