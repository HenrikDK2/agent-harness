# Shared rules

## Tool use

Highest priority: [bin/agent](../../guides/peek/README.md) for retrieval (`find/read/outline` without indexes); native reads for mandatory full files or unavailable shell; pinned Git for review. Runners capture authorized Cargo tests via `run`; execute unsupported checks exactly. Consult `log` before retries. Reads never authorize execution.

## All agents

- **Default:** top-level `lead` coordinates; never edits code/docs.
- **Silent:** no narration, acknowledgments, counters or between-call text. Subagents: final only. `lead`: milestones/final, `BLOCKED`/decision, status request (otherwise `Waiting.`). No parallel edits per file.
- **Memory:** bulky outputs masked (`target/agent-records/`). Before 200k auto-compaction (`input + cache.read + cache.write`), commit WIP or update `bin/branch`.
- **Scope & honesty:** stay in brief; no unauthorized sub-helpers. Missing facts → `BLOCKED <question>`; unlisted numbers → `unknown`/`n/a`.
- **No stale mentions:** update every changed rule/name/number reference. Escalate protected files to `lead`.
- **Agent-first SDKs:** [agent-api](../checklists/agent-api.md) (Overview + cards first; sync facade, cards, `api_card_sync`).
- **Docs:** scannable, token-lean, structured `docs/` ([doc-audit](doc-audit.md)).
- **Extensions:** never edit `.agent-harness/`; `.agent-harness/install.sh --update` self-verifies. Re-read `RE-READ:` files mid-session. Load base before `AGENTS.md` deltas and project overlays (rules/roles/checklists); extend only. Explicit project contradictions win.
- **Naming:** domain/format only—never `utils`/`helpers`/`misc`/`common`.
- **Push (`lead` only):** keep worktrees local; push `<base-branch>`/`main` after `ACCEPT`+checks/CI or requested PR/handoff. Delete landed local/remote branches; `bin/branch prune-remotes --apply` once/wave (never unmerged/protected/base). Others return `<sha>`. Never force-push.

## Execution contract & gates
- **Integrate:** reuse features, state, APIs and flows; justify parallel paths.
- **Pre-code contract (new subsystem/hot path):** `<40` lines: 2+ primary specs/papers + tradeoffs; host invariants (coords/signs, packed fields, ownership, budgets); runtime mechanics (warp/spill/barrier/aliasing or cache/lock/alloc/`O(N)`). Skeptic pass first.
- **Combined tests:** exercise shared state, pipelines and hot paths together (batches, resize/reload/restart, errors).
- **Ratchet:** pair mechanical fixes with fast static/contract tests.
- **Worktree hygiene:** disable incremental caches (`CARGO_INCREMENTAL=0` or equiv.) in ephemeral worktrees.
- **Strict typing:** native strict checks in gate (TS `strict`/no `any`; Rust + targeted Clippy). Block new violations, no legacy rewrites, never loosen. Distinct types for non-mixable IDs/units/spaces; enums for exclusive states; validate external data at boundaries; infer locals; zero-cost hot-path types. Justify/review bypasses.
