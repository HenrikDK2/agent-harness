# Shared shell rules

Applies to shell-enabled agents.

- **Search before read:** use `bin/peek find`, `bin/peek outline`, `bin/peek read`, or `git diff` first; read tight line ranges only.
- **Denied commands:** `cat`, `sed`, `head`, and `tail` are denied anywhere in a shell command. Use the read tool or `bin/peek` instead; if a call is refused, rewrite and retry—never stop.
- **Bounded checks:** run builds, linters, and tests via `<verify-cmd>` (keep failure output capped).
