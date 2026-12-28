# Shared rules

## Tool use

Use [agent](../../guides/agent/lookups.md) for bounded lookups. Read instructions and files ≤400 lines in full via native reads (missing → `BLOCKED <path>`). Skip unchanged rereads. Each call caps at 8,000 bytes: send independent reads as separate calls in one turn, never joined with `;`.

## All agents

- **Optimize:** Maximize real end-to-end performance without compromising quality or correctness. Follow [optimization.md](optimization.md) whenever optimization is requested.

- **Final verification:** run only after all edits ([checks](checks.md)).
- **Quiet:** Tool-calling replies: calls only. No progress notes, even when reminded. Reports: short, plain.
- Stay in brief; no unauthorized helpers or parallel edits to one file. Missing facts → `BLOCKED <question>`; unlisted numbers → `unknown`.
- Only `lead` pushes (cloud workers also push their briefed branch); others return `<sha>`. Never force-push.
- Never edit the global harness checkout from a project task. Repo `AGENTS.md` and `docs/agents/` overlays win only on explicit contradiction.
- Commit WIP before auto-compaction.
