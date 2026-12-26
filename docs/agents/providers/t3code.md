# T3 Code setup

Multi-provider host (`T3CODE_THREAD_ID`). Global skills live in `~/.agents/skills/` (`grill-me`) and hooks in `~/.agents/hooks.json`; repos optionally add `AGENTS.md`.

## Multi-provider routing
- Call `orchestrator_capabilities` once per thread before the first dispatch — even in `/swarm` — (again only after an error or user provider change) to inspect enabled `providers`, models, and effort `options` (`reasoningEffort` on `codex`, `effort` on `claudeAgent`, `thought_level` on `antigravity`).
- Map [bands](../rules/token-quality.md#1-bands) using only enabled provider files ([Anthropic](anthropic.md), [OpenAI](openai.md), [Google](google.md)); skip disabled ones.
- **Alternate providers:** when >1 provider is enabled, never use the same provider for both `worker` and `reviewer` (e.g. OpenAI ↔ Claude/Gemini; alternate implementers away from the lead when practical). Use the cheapest enabled band for `scout`/`runner`.
- In `/swarm`, dispatch cross-provider workers/reviewers via `delegate_task` (or another model family from `swarm(action="models")` on the board); never let `/swarm`'s single-model default override provider alternation.
- Always pass explicit `target: { providerInstanceId, model, options }`. Report unavailable models rather than silently switching.

## Dispatch
- Use `delegate_task` (`mode: "async"`) for cross-provider models, custom options, background work, or isolated checkouts (`isolation: "worktree"`). Children start fresh; never create worktrees in the shell or `task`.
- Role mapping: `worker` → `implementation` + `worktree`; `reviewer` → `review` + `shared`; `scout` → `research` + `shared`; `runner` → `test` + `shared`.
- Omit `runtimeMode` unless approval prompts are requested. Reserve `t3_thread_launch`/`create_threads` for user-requested top-level threads.
- **Mandatory brief header:** T3 children do not inject OpenCode per-role `system` prompts. Start every `task` with the band line and `role: <role>, not lead; read <exact harness files> in full first`.

## Follow-ups & cache reuse
- End your turn and wait for wakeups; never poll `task_status`. Use `tool_search`/`tool_call` for deferred tools (`t3_thread_read`, `t3_thread_send`, `task_cancel`, `t3_worktree_list`).
- Send fix passes and open-reject re-reviews (`prev..candidate`) to the existing child via `t3_thread_send` ([lead.md](../roles/lead.md)); stop obsolete delegates with `task_cancel` (never `t3_thread_interrupt`).
- Non-hooked hosts (Codex, Antigravity): batch turn-1 reads, use `agent` (`find`, `read`, `outline`), and reuse warm sessions.
