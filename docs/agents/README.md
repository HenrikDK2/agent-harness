# Agent guide

For `lead`; other roles skip this page. All agent instructions live inside `.agent-harness/docs/agents/` (or `docs/agents/` inside the harness repo).

## Roles (`roles/`)

| Role | Use for |
| --- | --- |
| [lead](roles/lead.md) | Planning, briefs, acceptance, final reporting |
| [runner](roles/runner.md) | Mechanical edits, reruns, collecting results, docs-only writing |
| [scout](roles/scout.md) | Web, docs and code lookups |
| [worker](roles/worker.md) | Fixes, features, tests, docs inside a code change |
| [worker-big](roles/worker.md) | Multi-module features, design-heavy changes, rejected-branch takeovers |
| [worker-top](roles/worker.md) | Takeovers after repeated rejects; concurrency, crafted-input, flaky-timing |
| [researcher](roles/researcher.md) | Claims that could change a decision |
| [reviewer](roles/reviewer.md) | Breaking risky changes |
| [reviewer-light](roles/reviewer-light.md) | Small code branches |
| [reviewer-docs](roles/reviewer-docs.md) | Docs-only review and doc-health audits |

Effort follows the agent: `worker` high, `worker-big` extra high; else medium; low for trivial tasks. **Security work always runs at high** (auth, privilege escalation, sandboxing, IPC/protocol parsing, path traversal/share guards, cache trust, `unsafe`/memory safety, service units).

## Structure

- **Rules:** [shared](rules/shared.md), [shared-shell](rules/shared-shell.md), [token-quality](rules/token-quality.md), [doc-audit](rules/doc-audit.md).
- **Checklists:** [failure checklists](checklists/README.md), [common rejects](checklists/rejects.md).
- **Providers:** [OpenCode](providers/opencode.md), [Anthropic](providers/anthropic.md), [OpenAI](providers/openai.md), [Google](providers/google.md).

## Flow & limits

Investigate -> brief -> `DONE` or `BLOCKED` -> review -> integrate to `<base-branch>` -> CI. Parallel agents use separate Git worktrees from `origin/<base-branch>`. After a fix, a scout searches for the same mistake elsewhere.

Tool results cut at 400 lines or 8,000 bytes (see [shared](rules/shared.md) for context limits). Roles are guard rails; CI, review, and explicit approval protect the repository.
