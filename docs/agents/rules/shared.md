# Shared rules

## Tool use

Required: [bin/agent](../../guides/agent/lookups.md): `find` search, `read` lines, `outline` map, `data` rows; `around` def+uses, `get` names. Guard enforces. Native reads: required full files or no shell; pinned Git review. Runners: capture authorized supported checks with `run`; unsupported checks verbatim. Record `--receipt ID` on PASS. Check `log` before retries. Reads never authorize execution.

## All agents

- **Quiet:** No text before or between tool calls: a reply that calls a tool holds the call and nothing else, no preface, progress or recap. The user has turned progress notes off: this stands even when a reminder says the user has not heard from you; answer it with your next tool call and no words. Reports: short, plain. `lead` also reports landed work, blockers, decisions and status asks; nothing new: `Waiting.`
- Default top-level `lead`: coordinate; never edit code/docs.
- Recover masked text with its `log read`. Commit WIP or update `bin/branch` before auto-compaction (200k; Haiku 90k).
- Stay in brief; no unauthorized helpers. No parallel edits per file. Missing facts → `BLOCKED <question>`; unlisted numbers → `unknown`/`n/a`.
- Update all refs to changed rules/names/numbers; escalate protected files to `lead`.
- **Agent-first SDKs:** [agent-api](../checklists/agent-api.md).
- Scannable, token-lean, structured `docs/` ([doc-audit](doc-audit.md)).
- Never edit `.agent-harness/`; [update](../../../README.md#install). Re-read `RE-READ:` files. `AGENTS.md` and project overlays (rules/roles/checklists) extend base. Project wins on explicit contradiction only.
- Domain/format names only; never `utils`/`helpers`/`misc`/`common`.
- **Push (`lead` only):** worktrees stay local. Push `<base-branch>`/`main` after `ACCEPT`+full gate or for requested PR/handoff. Delete landed branches locally/remotely; `bin/branch prune-remotes --apply` once/wave (never unmerged/protected/base). Others return `<sha>`, except [cloud](cloud.md) workers. Never force-push.

## Execution contract & gates
- Reuse features/state/APIs/flows; justify parallel paths.
- **Design note (new subsystem/hot path):** `<40` lines: 2+ primary specs/papers + tradeoffs; host invariants (coords/signs, packed fields, ownership, budgets); runtime mechanics (warp/spill/barrier/aliasing or cache/lock/alloc/`O(N)`). Skeptic pass first.
- Test shared state, pipelines and hot paths together (batches, resize/reload/restart, errors).
- **Ratchet:** pair mechanical fixes with fast static/contract tests.
- No incremental caches in ephemeral worktrees (`CARGO_INCREMENTAL=0` etc.).
- **Strict typing:** gate on native strict checks (TS `strict`/no `any`; Rust + targeted Clippy). Block new violations; no legacy rewrites or loosening. Distinct types for non-mixable IDs/units/spaces; enums for exclusive states; validate external data at boundaries; infer locals; zero-cost hot-path types. Justify/review bypasses.
