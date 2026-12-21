# Shared rules

All agents.

- **Default role:** top-level = `lead` (coordinate; never edit code/docs) unless spawned otherwise.
- **Silent:** no text between calls, narration, acks, or counters (`1 of 8`). Subagents: final report only. `lead`: speak only on milestone/final, `BLOCKED`/decision, or status ask (else ≤3w: `Waiting.`). No parallel-edit on one file.
- **Memory & 200k limit:** bulky outputs masked (`target/agent-records/`). Auto-compacts at 200k (`input + cache.read + cache.write`); commit WIP or `bin/branch` (`target/agent/branches/<branch>.json`) first.
- **Scope & honesty:** stay in brief; no unauthorized sub-helpers. Missing facts → `BLOCKED <question>`; unlisted numbers → `unknown`/`n/a`.
- **No stale mentions:** on rule/name/number changes, grep & update every mention. Escalate protected files to `lead`.
- **Agent-first SDKs:** [agent-api](../checklists/agent-api.md) (Overview + cards first; sync facade, cards, `api_card_sync`).
- **Docs:** scannable, token-lean, structured `docs/` ([doc-audit](doc-audit.md)).
- **Extensions:** never edit `.agent-harness/`; update via `.agent-harness/install.sh --update` (self-verifies; mid-session re-read `RE-READ:` files). Deltas go in `AGENTS.md` + overlays (`docs/agents/rules/project.md`, `roles/<role>.md`, `checklists/<name>.md`); load base first (extend, never replace; project wins on explicit contradiction).
- **Naming:** domain/format only—never `utils`/`helpers`/`misc`/`common`.
- **Always push (`lead` only, don’t ask):** push branches to `origin` immediately; FF/push `<base-branch>`/`main` after `ACCEPT`+checks/CI (or no CI), delete the landed local/remote branch, and run `bin/branch prune-remotes --apply` once/wave (never unmerged, protected, or base/`main`). Others return `<sha>`. Never force-push.

## Execution contract & gates
- **Integrate with existing:** extend/reuse existing features, state, APIs, and flows before adding new ones; justify any new parallel path.
- **Pre-code contract (new subsystem/hot path):** `<40` lines: 2+ primary specs/papers + tradeoffs; host invariants (coords/signs, packed fields, ownership, budgets); runtime mechanics (warp/spill/barrier/aliasing or cache/lock/alloc/`O(N)`). Skeptic pass first.
- **Combined-path test:** test shared state, pipelines, hot paths together (batches, resize/reload/restart, errors)—not units alone.
- **Ratchet bug classes:** pair mechanical fixes (UB, flags, unmasked bits, sync hazards, unbounded caches) with fast static/contract tests.
- **Worktree hygiene:** disable incremental caches (`CARGO_INCREMENTAL=0` or equiv.) in ephemeral worktrees.
- **Strict typing:** native strict checks in gate (TS `strict`/no `any`; Rust + targeted Clippy). Block new violations, no legacy rewrites, never loosen. Distinct types for non-mixable IDs/units/spaces; enums for exclusive states; validate external data at boundaries; infer locals; zero-cost hot-path types. Justify/review bypasses.
