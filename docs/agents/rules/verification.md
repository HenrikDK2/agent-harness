# Verification

Run cheap checks first; verify accepted batches in a warm workspace.

- Workers run non-compiling checks (<10s) and Cargo checks of single packages. They skip heavy builds, whole workspaces, `<project-gate>` and mutation checks, except for warm-build tuning.
- Reviewers audit diffs while workers start the next independent phase.
- Batch `ACCEPT`ed groups in one warm `runner` with a shared cache for `<project-gate>` and compiled tests. Run full suites in CI.
- Check the base gate once per batch. Record known failures by rule, file, and summary. Block only new or regressed failures during fixes; require the full gate before landing. List environment skips and apply the [Rule of Two](../checklists/rejects.md).
