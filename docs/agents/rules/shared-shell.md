# Shared shell rules

Applies to shell-enabled agents.

- **Read vs. outline:** `outline` lists headings/symbols only—never claim a file was read from an outline. Read instruction and small files (`<=400` lines) in full with the read tool; use `bin/peek` (`find`/`outline`, or `.agent-harness/bin/peek read` if the repo’s `bin/peek` lacks `read`) for tight ranges on large files. Never reread unchanged files.
- **Denied commands:** `cat`, `sed`, `head`, and `tail` are blocked in command positions by `.opencode/compact/shell-guard.ts`. Use the read tool or `bin/peek` instead; if a call is refused, rewrite and retry—never stop.
- **Bounded checks:** run builds, linters, and tests via `<verify-cmd>` with quiet/failure-only flags (`-q`, `--tb=short`, `--stat`) so the 8,000-byte cap keeps errors.
