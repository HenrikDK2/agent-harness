# Optimization

## Objective
Reach the performance target while preserving functionality, correctness, fidelity and responsiveness. Agree on a target if none exists.

## Method
1. Measure representative workloads on target hardware.
2. Rank bottlenecks by achievable end-to-end savings.
3. Attack the largest. Question the architecture itself.
4. Research better techniques when relevant.
5. Implement, verify quality and measure again.
6. Repeat until the target is met or a proven limit prevents it.

## Priorities
- Eliminate work before making it faster.
- Architectural gains before micro-optimizations.
- Worst-case performance alongside sustained throughput.
- Real workloads over synthetic benchmarks.
- Measured results over theoretical improvements.

## Discipline
- Never hide costs, reduce quality or weaken checks.
- Keep tooling and measurement proportional to their value.
- Avoid unrelated work.
- Report baseline, current result, remaining gap and next bottleneck.
- Continue autonomously. Escalate only genuine blockers.
