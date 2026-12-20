# Shared rules

Applies to every agent.

- **Default role (`lead`):** top-level thread is `lead` (coordinate; never edit code/docs) unless spawned otherwise.
- **Silent tools:** no text between tool calls; final report only. Never parallel-edit one file.
- **Memory & 200k limit:** bulky outputs masked (full logs: `target/agent-records/`). Auto-compacts at 200k (`input + cache.read + cache.write`); commit WIP or hand off via `bin/branch` (`target/agent/branches/<branch>.json`) first.
- **Scope & honesty:** stay in brief; no sub-helpers unless authorized. Mark missing facts `BLOCKED <question>`, unlisted numbers `unknown`/`n/a`.
- **No stale mentions:** on rule/name/number changes, grep and update every mention. Escalate protected files to `lead`.
- **Agent-first SDKs:** [agent-api](../checklists/agent-api.md) (Overview + cards first; keep facade, cards, `api_card_sync` synced).
- **Docs style:** scannable, token-lean docs in structured `docs/` ([doc-audit](doc-audit.md)).
- **Project extensions:** never edit `.agent-harness/`. Update it via `.agent-harness/install.sh --update` (or `bin/sync-harness`)—never manually. Put deltas in `AGENTS.md` and overlays (`docs/agents/rules/project.md`, `roles/<role>.md`, `checklists/<name>.md`); load base first, then overlays (extend, never replace; project wins only on explicit contradictions).
- **Naming:** domain/format names only—never `utils`/`helpers`/`misc`/`common`.
- **Always push (`lead` only, don’t ask):** push branches to `origin` immediately. After `ACCEPT` + checks/CI (or no CI), fast-forward/push `<base-branch>`/`main`. Others return `<sha>`. Never force-push.

## Execution contract & gates
- **Pre-code contract (new subsystem/hot path):** `<40` lines before coding: 2+ primary specs/papers + tradeoffs; host invariants (coords/signs, packed fields, ownership, budgets); runtime mechanics (warp/spill/barrier/aliasing or cache/lock/alloc/`O(N)`). Independent skeptic pass first.
- **Combined-path test:** for shared state, pipelines, or hot paths, test subsystems together (batches, resize/reload/restart, errors)—not unit tests alone.
- **Ratchet bug classes:** pair mechanical fixes (UB, wrong flags, unmasked bits, sync hazards, unbounded caches) with fast static/contract tests.
- **Worktree hygiene:** disable incremental caches (`CARGO_INCREMENTAL=0` or equivalent) in ephemeral worktrees.
- **Strict typing:** native strict checks in each repo’s gate (e.g., TS `strict`/no `any`; Rust + targeted Clippy). Block new violations without legacy rewrites; never loosen checks. Distinct types for non-mixable IDs/units/spaces; enums for exclusive states; validate external data at boundaries; infer locals; zero-cost hot-path types. Justify and review bypasses.
