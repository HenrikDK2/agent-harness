# Shared shell rules

Applies to shell-enabled agents.

- **Search before read:** use `bin/peek` (`find`, `outline`, `read`) or `git diff` first; read tight line ranges only (never read a >400-line file whole or reread an unchanged file).
- **Denied commands:** `cat`, `sed`, `head`, and `tail` are blocked in command positions by `.opencode/compact/shell-guard.ts`. Use the read tool or `bin/peek` instead; if a call is refused, rewrite and retry—never stop.
- **Bounded checks:** run builds, linters, and tests via `<verify-cmd>` with quiet/failure-only flags (`-q`, `--tb=short`, `--stat`) so the 8,000-byte cap keeps errors.
