# Checks

Run a check only when its result can differ. Unsure: run. Never skip, loosen or remove one; the full gate before merge stays.

## Before each run

1. Name what changed since that check last passed. Run it only if the change can alter its result. Tests that read source as text count comments.
2. Use the smallest proof:
   - Docs page: docs check only.
   - Comment only: lint, plus comment examples run as tests.
   - One test: that test, plus lint.
   - Code: the changed package's tests once, after all edits, before the report. Dependents and the full suite belong to the lead's gate.
3. After a failure, rerun only what failed; then the package's tests once more only if code changed.
4. A pass holds while code, command and environment are the same: report it with its commit; don't repeat it. Requirements for exact-SHA evidence still apply.
5. Before running, delete your stale build output; keep used caches.

## Verification

Workers run affected tests and lint. Record the commit SHA, exact command, result, and artifact paths together on the first run. Reviewers use that evidence.
Run the full gate once per completed user task, through one runner,
after review fixes. Rerun only failed or invalidated checks.
Use targeted automated proof for routine changes. Batch discretionary GUI checks at the end of the roadmap.
Run required GUI checks when due or when needed to prove the fix.
Never weaken tests, review requirements or mandatory CI.
