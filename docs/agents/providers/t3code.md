# T3 Code setup

Multi-provider orchestration host (`T3CODE_THREAD_ID`). Global skills live in `~/.agents/skills/` (including `grill-me`) and hooks in `~/.agents/hooks.json`; repos optionally add `AGENTS.md`.

## Multi-provider band routing

- Call `orchestrator_capabilities` once per thread before the first `delegate_task` (again only after an error or user-named provider change) to inspect enabled `providers`, models, and effort `options` (`reasoningEffort` on `codex`, `effort` on `claudeAgent`, `thought_level` on `antigravity`).
- Map [bands](../rules/token-quality.md#1-bands) using only enabled provider files ([Anthropic](anthropic.md), [OpenAI](openai.md), [Google](google.md)); skip disabled ones.
- **Cross-provider review:** when >1 provider is enabled, pick a different provider for `reviewer` than the `worker` that wrote the diff (and the cheapest enabled band for `scout`/`runner`).
- Always pass explicit `target: { providerInstanceId, model, options }`. If a requested provider or model is unavailable, report it rather than silently switching.

## Dispatch

- Use `delegate_task` (`mode: "async"`, default) for cross-provider models, custom `target.options`, background work, or isolated checkouts (`isolation: "worktree"`). Children start fresh without parent history. Never create a child's worktree in the shell or inside `task`.
- Role mapping:
  - `worker`: `role: "implementation"`, `isolation: "worktree"`.
  - `reviewer`: `role: "review"`, `isolation: "shared"` (read-only committed-SHA audit).
  - `scout`: `role: "research"`, `isolation: "shared"`.
  - `runner`: `role: "test"`, `isolation: "shared"`.
- Omit `runtimeMode` unless human approval prompts are explicitly requested (`approval-required` pauses for input; it is not read-only). Reserve `t3_thread_launch` and `create_threads` for user-requested top-level threads, not subagents.
- **Brief header (mandatory):** T3 Code children load `AGENTS.md` without OpenCode per-role `system` injection. Begin every `task` with the band line and `role: <role>, not lead; read <exact harness files> in full first` so the child never defaults to `lead`.

## Follow-ups and worktrees

- End your turn and wait for completion wakeups; never poll `task_status`. Use `tool_search` and `tool_call` for deferred tools (`t3_thread_read`, `t3_thread_send`, `task_cancel`, `t3_worktree_list`).
- Send fix passes to an existing child thread with `t3_thread_send`; stop obsolete delegates with `task_cancel` (never `t3_thread_interrupt` on a child).

## Cache reuse

- Send open-reject re-reviews (`prev..candidate`) to the same reviewer thread via `t3_thread_send` ([lead.md](../roles/lead.md)), resending prior findings and SHAs if compacted; reserve fresh `delegate_task` for new reviews.
- Non-hooked hosts (Codex/`gpt-6.2-sol`, Antigravity/`gemini-4-neon`): batch turn-1 reads, prefer `agent` (`find`, `read`, `outline`) over raw `cat`/`grep`, and reuse warm sessions over tiny single-pass threads.
