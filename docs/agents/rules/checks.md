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

## The command wrapper

`bin/agent run` and `bin/agent check` store each pass under a hash of files, command, working directory, tool versions and environment (session and terminal variables aside), per worktree. An identical request answers `already passed at <commit>` without running. OpenCode workers and runners use it for plain Cargo and committed commands. Force a run with `--force`, or `AGENT_FORCE=1` before a plain command. A receipt needs a pass at the current `HEAD`; the merge gate runs with `--force`.

Never reused: failures; inputs that ever failed (flaky); commands containing `bench`, `perf` or `timing` or listed under `never` (list flaky and timing checks there); inputs that changed during the run or cannot be hashed; `check --raw`.

## Project bindings

Commit `.agent-checks.json` at the root; only the committed version counts. Without it every change is code.

```json
{
  "checks": [
    {"run": ["python3", "-m", "unittest", "tests.unit"],
     "ignore": ["docs/*", "*.md"],
     "comments": {"*.py": ["python3", "tools/strip_comments.py"]}}
  ],
  "inputs": ["config/local.toml"],
  "never": [["cargo", "test", "-p", "load-test"]]
}
```

- `run`: an exact command, judged by exit status, in any language.
- `only` / `ignore`: globs of files that can or cannot change its result; `*` crosses folders.
- `comments`: per glob, a command printing a file without comments. Keep comments that run as tests; omit it for lint and source-reading tests.
- `inputs`: ignored files that checks read. `never`: command prefixes.

A wrong glob or filter hides changes: list only what cannot affect the result.
