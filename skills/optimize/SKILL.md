---
name: optimize
description: Make something faster, smaller or smoother, with proof and no visible loss. Use for low fps, lag, stutter, slow builds, high CPU, GPU or memory use, or a target such as "3 ms".
---

# Optimize

A guess is not a cause, and a benchmark is not what the user feels. Measure where the user feels it.

1. **Reproduce the user's case**: their scene, size, settings and machine, in a release build. Write down median, p95, p99 and worst, and the noise between two identical runs.
2. **Find the cause.** Profile. Split the time until one part explains most of it. Is it CPU, GPU, memory, disk or waiting? Say the number it could save at best. Too small? Look elsewhere.
3. **Pick the largest win**, in this order: do not do it at all, do it once, do it less often, do it only for what changed or is seen, do it in parallel, do it with better code.
4. **Change one thing.** Run the same measurement. Keep it only if the gain is clearly above the noise. Otherwise undo it.
5. **Compare the result** side by side, moving as well as still. Any visible or functional loss is a failure, unless the user agreed to it.
6. Repeat until the target is met. Two ideas in a row failed? Profile again, or look up how others solve it.

Watch for: work that grows with the size of the whole instead of the part in use, work repeated every frame, allocations in hot paths, waiting on locks or the GPU, caches that never hit, and a cost that only moved elsewhere.

Report before and after in one table, on which machine and case, and what is still the largest cost. Leave a test or budget that fails if it gets slow again.
