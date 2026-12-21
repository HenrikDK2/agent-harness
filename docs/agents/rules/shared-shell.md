# Shared shell rules

Applies to shell-enabled agents.

- **Read vs. outline:** `outline` lists headings/symbols only—never claim a file was read from an outline or failed command. Read instruction and small files (`<=400` lines) in full with the read tool (report `BLOCKED <path>` if missing/unreadable). For tight ranges on large files, use `.agent-harness/bin/peek read` if the repo’s own `bin/peek` lacks `read` or differs on `find` syntax. Never reread unchanged files.
- **Inspection:** use `bin/peek find PATTERN [PATH]` for searches and `read FILE START-END` for ranges. OpenCode redirects interactive search and file dumps, including pipelines. Retry with the suggested command. For repeated lookups see [indexed peek](../../guides/peek/README.md).
- **Bounded checks:** run builds, linters, and tests via `<verify-cmd>` with quiet/failure-only flags (`-q`, `--tb=short`, `--stat`) so the 8,000-byte cap keeps errors.
