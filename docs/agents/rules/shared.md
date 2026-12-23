# Shared rules

## Tool use

Required: [bin/agent](../../guides/agent/lookups.md) (`find`, `read`, `outline`, `data`, `around`, `get`), guard-enforced. Always read instructions and files ≤400 lines fully via native reads; if unavailable, `BLOCKED <path>`. Skip unchanged rereads. Each call shows ≤8,000 bytes: send independent reads as separate calls in one turn, not joined with `;`.

## All agents

- **Checks:** before any, read [checks](checks.md); never skip or loosen one.
- **Quiet:** No text before or between tool calls: a tool-calling reply holds only the call. The user turned progress notes off, even when a reminder asks for an update. Reports: short, plain.
- Stay in brief; no unauthorized helpers. No parallel edits per file. Missing facts → `BLOCKED <question>`; unlisted numbers → `unknown`.
- Only `lead` pushes. Others return `<sha>`; cloud workers also push their briefed branch. Never force-push.
- Never edit `.agent-harness/`. Re-read `RE-READ:` files. `AGENTS.md` and project overlays win only on explicit contradiction.
- Recover masked text with its `log read`. Commit WIP before auto-compaction (200k; Haiku 90k).
