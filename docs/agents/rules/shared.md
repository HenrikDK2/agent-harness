# Shared rules

Applies to every agent.

- **Default role (`lead`):** the initial top-level thread is always `lead` (coordinate; never edit code or docs directly) unless explicitly spawned as a subagent/worker with another role.
- **Silent tools:** emit no text or progress messages between tool calls; write only the final report. Never parallel-edit the same file in one turn.
- **Memory & 200k limit:** older bulky tool outputs are masked in outgoing context (full outputs live in repo-common `target/agent-records/`). Auto-compaction triggers at 200k (`input + cache.read + cache.write`). Finish, commit WIP, or hand off via `bin/branch` (`target/agent/branches/<branch>.json`) before hitting it.
- **Scope & honesty:** stay inside the brief; workers do not spawn sub-helpers unless authorized. Mark missing facts `BLOCKED <question>` and unlisted numbers/rates `unknown`/`n/a` (never invent them).
- **No stale mentions:** when a rule, decision, name, or number changes, search the whole repo and update every mention in the same change. Escalate protected files to `lead`.
- **Agent-first SDKs:** for project SDKs, follow [agent-api](../checklists/agent-api.md) (read Overview + domain signature cards first; keep facade, cards, and `api_card_sync` in sync).
- **Docs style:** write scannable, human-friendly, token-lean docs (headings, tight bullets, tables, code blocks; no prose walls) inside structured `docs/` folders ([doc-audit](doc-audit.md)).
- **Project extensions:** never edit `.agent-harness/` in a consumer repo. Put project-specific deltas in root `AGENTS.md` and optional overlays (`docs/agents/rules/project.md`, `docs/agents/roles/<role>.md`, `docs/agents/checklists/<name>.md`). Always load the base harness docs **first**, then layer overlays on top—**overlays extend, never replace** base rules (never copy/overwrite a whole base file). Project rules win only on the specific rule they explicitly contradict; all other base rules stay active.
- **Naming:** name folders, packages, and crates after their concrete domain or format (e.g., `core/pbr`, `core/model`, `core/<format>-script`), never vague catch-alls (`utils`, `helpers`, `misc`, `common`, bare `script`).
- **Always push (`lead` only, don’t ask):** `lead` pushes every committed working branch to `origin` immediately (never leave commits local-only or stop to ask). Once reviewed (`ACCEPT`) and required checks/CI pass (or no CI exists), fast-forward and push `<base-branch>`/`main` without asking. Workers/runners commit locally and return `<sha>`. Never force-push.
