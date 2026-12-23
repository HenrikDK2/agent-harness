# Passing checks are not rerun

`bin/agent run` and `bin/agent check` store each pass under a hash of its inputs. The same request is answered with `already passed at <commit>`, and nothing runs.

Inputs: every tracked and untracked file, the command, the working directory, tool versions and the environment (session and terminal variables aside). Each worktree has its own store.

## Never reused

- A failure. Inputs that ever failed are treated as flaky, even after a later pass.
- Timing: commands containing `bench`, `perf` or `timing`, and those listed under `never`.
- Inputs that changed during the run or cannot be hashed (dirty submodule, `assume-unchanged` files).
- `check --raw`, which is asked for its output.

Force a run: `--force`, or `AGENT_FORCE=1` in front of a plain Cargo command. A receipt still needs a pass at the current `HEAD`, so the merge gate runs with `--force`.

## Project bindings

Commit `.agent-checks.json` at the project root; only the committed version counts. Without it every change is code.

```json
{
  "checks": [
    {"run": ["python3", "-m", "unittest", "tests.unit"],
     "ignore": ["docs/*", "*.md"],
     "comments": {"*.py": ["python3", "tools/strip_comments.py"]}},
    {"run": ["go", "test", "./..."], "ignore": ["docs/*"]}
  ],
  "inputs": ["config/local.toml"],
  "never": [["cargo", "test", "-p", "load-test"]]
}
```

- `run`: the exact command. `bin/agent run --format check` also accepts it, judged by exit status, in any language. The OpenCode plugin does not route such commands to capture yet.
- `only` / `ignore`: globs of files that can or cannot change its result. `*` crosses folders.
- `comments`: per glob, a command that reads a file and prints it without comments. Keep comments that run as tests. Leave it out for lint and for tests that read source as text.
- `inputs`: files Git ignores that checks read. `never`: command prefixes.

A wrong glob or filter can hide a change: list only what cannot affect the result.
