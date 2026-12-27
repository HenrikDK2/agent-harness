# Checks

Run a check when a change can affect its result or you are unsure. Keep all required checks and the full gate.

## Before each run

1. Name what changed since the last pass. Tests that read source as text count comments.
2. Iterate with focused checks; use the smallest proof:
   - Docs page: docs check only.
   - Comment only: lint, plus comment examples run as tests.
   - One test: that test, plus lint.
   - Code: the changed package's tests once, after edits settle. Dependents and the full suite belong to the lead's gate.
   - Code review fix: reuse the warm worktree. Run `fmt`, size/policy checks, strict lint (Rust: `--no-deps`), then affected crate and regression tests.
3. After a failure, rerun only what failed; rerun the package once more only if code changed.
4. A pass holds while code, command, and environment match: report it with its commit; don't repeat it. Exact-SHA evidence requirements still apply.
5. Before running, delete your stale build output; keep used caches.

## Build slots

- Use the shared build lock for builds and tests. Cap slots to host CPU and RAM (1–2 on ≤8 cores). Reserve `--exclusive` for hardware timing or allocation benchmarks; prevent later shared jobs from overtaking pending `--exclusive` checks. Never raise caps or kill active jobs.
- Run standalone formatters outside the lock. Batch short static checks needing the lock into one acquisition.

## Verification

Workers run focused affected tests and lint, recording commit SHA, exact command, result, and artifact paths together on the first run; reviewers reuse that evidence.
Batch overlapping package runs once on the integrated candidate after edits settle.
Run the full gate once per completed user task on one warm runner after review fixes. Rerun only failed or invalidated checks.
Use targeted automated proof for routine changes. Batch discretionary GUI checks at roadmap end; run required GUI checks when due or needed to prove the fix.
Never weaken tests, review requirements, or mandatory CI.
