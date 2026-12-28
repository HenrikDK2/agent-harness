# T3 Code setup

Multi-provider host (`T3CODE_THREAD_ID`). Global skills live in `~/.agents/skills/` (`grill-me`) and hooks in `~/.agents/hooks.json`; repos optionally add `AGENTS.md`.

## Multi-provider routing
- Call `orchestrator_capabilities` once per thread before the first dispatch — even in `/swarm` — (again only after an error or user provider change) to inspect enabled `providers`, models, and effort `options` (`reasoningEffort` on `codex`, `effort` on `claudeAgent`, `thought_level` on `antigravity`).
- Use enabled provider files to select the [work band](../rules/token-quality.md#1-bands) or [reviewer model and effort](../rules/token-quality.md#2-reviewer-routing).
- Use the cheapest enabled band for routine `scout` lookups and `runner` checks; choose other subtasks by their actual risk.
- In `/swarm`, use `delegate_task` or select the routed model from `swarm(action="models")`.
- Always pass explicit `target: { providerInstanceId, model, options }`. Report unavailable models rather than silently switching.

## Dispatch
- Use `delegate_task` (`mode: "async"`) for cross-provider models, custom options, background work, or isolated checkouts (`isolation: "worktree"`). Children start fresh; never create worktrees in the shell or `task`.
- Role mapping: `worker` → `implementation` + `worktree`; `reviewer` → `review` + `shared`; `scout` → `research` + `shared`; `runner` → `test` + `shared`.
- Omit `runtimeMode` unless approval prompts are requested. Reserve `t3_thread_launch`/`create_threads` for user-requested top-level threads.
- **Mandatory brief header:** T3 children do not inject OpenCode per-role `system` prompts. Start every `task` with the band line and `role: <role>, not lead; read <exact harness files> in full first`.

## Follow-ups & cache reuse
- End your turn and wait for wakeups; never poll `task_status`. Use `tool_search`/`tool_call` for deferred tools (`t3_thread_read`, `t3_thread_send`, `task_cancel`, `t3_worktree_list`).
- Use `t3_thread_send` for [fix passes and re-reviews](../rules/escalation-and-gating.md#escalation--rejects). Stop obsolete delegates only with `task_cancel`.
- Non-hooked hosts (Codex, Antigravity): batch turn-1 reads, use `agent` (`find`, `read`, `outline`), and reuse warm sessions.
