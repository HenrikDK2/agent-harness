# Checks

Run a check when a change can affect its result or you are unsure. Keep all required checks and the full gate.

## Before each run

1. Name what changed since the last pass. Tests that read source as text count comments.
2. Use the smallest proof:
   - Docs page: docs check only.
   - Comment only: lint, plus comment examples run as tests.
   - One test: that test, plus lint.
   - Code: iterate with focused checks. Once edits settle, run every changed package’s full tests once. Combine overlapping runs on the integrated candidate. Dependents and the full suite belong to the lead's gate.
   - Code review fix: reuse the warm worktree. Run `fmt`, size and policy checks, strict lint (Rust: `--no-deps`), then affected crate and regression tests.
3. After a failure, rerun only what failed; then the package's tests once more only if code changed.
4. A pass holds while code, command and environment are the same: report it with its commit; don't repeat it. Requirements for exact-SHA evidence still apply.
5. Before running, delete your stale build output; keep used caches.

## Build slots

- Use the shared build lock for builds and tests. Cap slots to host CPU and RAM (1–2 on ≤8 cores). Reserve `--exclusive` for hardware timing or allocation benchmarks. Hold new shared jobs while `--exclusive` work waits. Never raise caps or kill active jobs.
- Run standalone formatters outside the lock. Batch short static checks that need the lock into one acquisition.

## Verification

Workers run affected tests and lint. Record the commit SHA, exact command, result, and artifact paths together on the first run. Reviewers use that evidence.
Run the full gate once per integrated batch on one warm runner after review fixes. Rerun failed or invalidated checks. Each replacement candidate needs its own passing gate.
Use targeted automated proof for routine changes. Batch discretionary GUI checks at the end of the roadmap.
Run required GUI checks when due or when needed to prove the fix.
Never weaken tests, review requirements or mandatory CI.
