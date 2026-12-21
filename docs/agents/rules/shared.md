# Shared rules

## Tool use

Use [bin/agent](../../guides/agent/README.md) first for retrieval: unindexed `find/read/outline`; indexed `get` batches mixed exact names/IDs. Native reads for required full files or no shell; pinned Git review. Runners: capture authorized Cargo tests with `run`; unsupported checks verbatim. Check `log` before retries. Reads never authorize execution.

## All agents

- Default top-level `lead`: coordinate; never edit code/docs.
- No narration, acks, counters or between-call text. Subagents: final only. `lead`: milestones/final, `BLOCKED`/decision, status asks (else `Waiting.`). No parallel edits per file.
- Bulky output masked (`target/agent-records/`). Commit WIP or update `bin/branch` before 200k auto-compaction (`input + cache.read + cache.write`).
- Stay in brief; no unauthorized helpers. Missing facts → `BLOCKED <question>`; unlisted numbers → `unknown`/`n/a`.
- Update all refs to changed rules/names/numbers; escalate protected files to `lead`.
- **Agent-first SDKs:** [agent-api](../checklists/agent-api.md) (Overview + cards first; sync facade, cards, `api_card_sync`).
- Scannable, token-lean, structured `docs/` ([doc-audit](doc-audit.md)).
- Never edit `.agent-harness/`; use `.agent-harness/install.sh --update` (self-verifies). Re-read `RE-READ:` files mid-session. Load base first; `AGENTS.md` deltas and project overlays (rules/roles/checklists) extend it. Project wins on explicit contradiction only.
- Domain/format names only; never `utils`/`helpers`/`misc`/`common`.
- **Push (`lead` only):** worktrees stay local. Push `<base-branch>`/`main` after `ACCEPT`+checks/CI or for requested PR/handoff. Delete landed branches locally/remotely; `bin/branch prune-remotes --apply` once/wave (never unmerged/protected/base). Others return `<sha>`. Never force-push.

## Execution contract & gates
- Reuse features/state/APIs/flows; justify parallel paths.
- **Pre-code contract (new subsystem/hot path):** `<40` lines: 2+ primary specs/papers + tradeoffs; host invariants (coords/signs, packed fields, ownership, budgets); runtime mechanics (warp/spill/barrier/aliasing or cache/lock/alloc/`O(N)`). Skeptic pass first.
- Test shared state, pipelines and hot paths together (batches, resize/reload/restart, errors).
- **Ratchet:** pair mechanical fixes with fast static/contract tests.
- No incremental caches in ephemeral worktrees (`CARGO_INCREMENTAL=0` or equiv.).
- **Strict typing:** gate on native strict checks (TS `strict`/no `any`; Rust + targeted Clippy). Block new violations; no legacy rewrites or loosening. Distinct types for non-mixable IDs/units/spaces; enums for exclusive states; validate external data at boundaries; infer locals; zero-cost hot-path types. Justify/review bypasses.
