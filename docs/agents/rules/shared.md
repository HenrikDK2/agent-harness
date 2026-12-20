# Shared rules

Applies to every agent.

- **Default role (`lead`):** top-level thread is always `lead` (coordinate; never edit code/docs) unless spawned with another role.
- **Silent tools:** emit no text between tool calls; write only the final report. Never parallel-edit one file.
- **Memory & 200k limit:** bulky outputs are masked (full outputs in repo-common `target/agent-records/`). Auto-compaction hits at 200k (`input + cache.read + cache.write`). Commit WIP or hand off via `bin/branch` (`target/agent/branches/<branch>.json`) beforehand.
- **Scope & honesty:** stay inside the brief; workers don’t spawn sub-helpers unless authorized. Mark missing facts `BLOCKED <question>` and unlisted numbers `unknown`/`n/a`.
- **No stale mentions:** on rule/name/number changes, grep the whole repo and update every mention. Escalate protected files to `lead`.
- **Agent-first SDKs:** follow [agent-api](../checklists/agent-api.md) (Overview + domain cards first; keep facade, cards, `api_card_sync` synced).
- **Docs style:** scannable, token-lean docs inside structured `docs/` folders ([doc-audit](doc-audit.md)).
- **Project extensions:** never edit `.agent-harness/` in consumer repos. Put deltas in root `AGENTS.md` and overlays (`docs/agents/rules/project.md`, `roles/<role>.md`, `checklists/<name>.md`). Load base **first**, then overlays (**extend, never replace**; project wins only on explicit contradictions).
- **Naming:** name folders/packages/crates after domain or format, never `utils`/`helpers`/`misc`/`common`.
- **Always push (`lead` only, don’t ask):** push committed working branches to `origin` immediately. After `ACCEPT` and checks/CI (or no CI), fast-forward and push `<base-branch>`/`main`. Workers/runners commit locally and return `<sha>`. Never force-push.

## Execution contract & gates
- **Pre-code contract (new subsystem/hot path):** before coding, write `<40` lines: 2+ primary specs/papers + tradeoffs; host seam invariants (coords/signs, packed fields, ownership, budgets); target mechanics (warp/spill/barrier/aliasing or cache/lock/alloc/`O(N)`). Run an independent skeptic pass first.
- **Combined-path test:** unit tests alone aren’t enough for shared state, pipelines, or hot paths—test subsystems together (batches, resize/reload/restart, error paths).
- **Ratchet bug classes:** fix mechanical defects (UB, wrong flags, unmasked bits, sync hazards, unbounded caches) with a fast static/contract test in the same fix.
- **Worktree hygiene:** disable incremental build caches (`CARGO_INCREMENTAL=0` or equivalent) in ephemeral worker worktrees.
