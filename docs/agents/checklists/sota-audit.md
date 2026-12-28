# Pre-optimization SOTA audit

Run **only on user-requested optimization** (broad, area, or multi-subsystem). Routine hot-path work uses [performance](performance.md).

Web queries name the exact domain/subsystem only — never project names, capture numbers, personal details, or internal paths.

- **Dispatch first** (parallel with profiling, before writing code): a `scout` runs Phase 1; then a read-only auditor (`worker`) runs Phase 2. Choose each subtask's band by its actual risk.
- **Phase 1 — Online research (before reading repo code):** search primary sources, papers, kernel/driver/runtime docs, and peer implementations for unused techniques across RAM, CPU, GPU/VRAM, I/O, and latency.
- **Phase 2 — Codebase audit (read-only):** compare current code against Phase 1 techniques and profiling data.
- **Output to `lead`:** skip already-solid techniques; list missing/suboptimal ones grouped by Latency, CPU, GPU/VRAM, and RAM/I/O with `file:line`, current vs. SOTA approach, expected impact, risk/invariants, and proving check.
- **Gate & lock-in:** `lead` folds findings into grouping, contracts, and worker briefs. Lock landed wins via [performance.md](performance.md#lock-in--regression-protection).
- **Rounds:** repeat measured rounds until a full scoped pass finds no safe improvement above noise (or user stops). Re-profile after each landed round; revert regressions. Re-run online research only for new bottlenecks/subsystems.
