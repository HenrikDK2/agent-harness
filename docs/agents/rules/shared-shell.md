# Shared shell rules

Applies to shell-enabled agents.

- **Read vs. outline:** `outline` lists headings/symbols only—never claim a file was read from an outline or failed command. Read instruction and small files (`<=400` lines) in full with the read tool (report `BLOCKED <path>` if missing/unreadable). For tight ranges on large files, use `.agent-harness/bin/peek read` if the repo’s own `bin/peek` lacks `read` or differs on `find` syntax. Never reread unchanged files.
- **Denied commands:** `cat`, `sed`, `head`, and `tail` are blocked in command positions by `.opencode/compact/shell-guard.ts`. Use the read tool or `bin/peek` instead; if a call is refused, rewrite and retry—never stop.
- **Bounded checks:** run builds, linters, and tests via `<verify-cmd>` with quiet/failure-only flags (`-q`, `--tb=short`, `--stat`) so the 8,000-byte cap keeps errors.
