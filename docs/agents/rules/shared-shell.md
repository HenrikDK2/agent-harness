# Shared shell rules

Applies to shell-enabled agents.

- **Search before read:** use targeted search/outline tools (or `git diff` / project peek helpers) first; read tight line ranges only.
- **Denied commands:** `cat`, `sed`, `head`, and `tail` are denied anywhere in a shell command. If a call is refused, rewrite and retry—never stop.
- **Bounded checks:** run builds, linters, and tests via `<verify-cmd>` (keep failure output capped).
