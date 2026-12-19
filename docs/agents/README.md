# Agent guide

For `lead`; other roles skip this page. All agent instructions live inside `.agent-harness/docs/agents/` (or `docs/agents/` inside the harness repo).

## Roles (`roles/`)

| Role | Default | Use for |
| --- | --- | --- |
| [lead](roles/lead.md) | Band 3 | Planning, grouping, briefs, acceptance, final reporting |
| [runner](roles/runner.md) | Band 1 | Mechanical/config/docs batches, rebases, reruns, collecting results |
| [scout](roles/scout.md) | Band 1 | Read-only web/docs/code lookups; Band 2 claim-disproof research |
| [worker](roles/worker.md) | Band 2 | **Default for code:** bounded fixes, full waves of localized items, small features, refactors, scoped tests/docs |
| [worker-big](roles/worker.md) | Band 3 | **Triggers only:** multi-module/state-machine redesign, ambiguous root cause, concurrency, security boundaries, or takeovers |
| [reviewer](roles/reviewer.md) | Band 3 | Breaking risky changes; Band 2 small deltas; Band 1 docs-only/audits |

Effort follows the role and chosen Band (`lead.md` sets defaults); **security work always runs at high**.

## Structure

- **Rules:** [shared](rules/shared.md), [shared-shell](rules/shared-shell.md), [planning](rules/planning.md), [token-quality](rules/token-quality.md), [doc-audit](rules/doc-audit.md).
- **Checklists:** [failure checklists](checklists/README.md), [common rejects](checklists/rejects.md).
- **Providers:** [OpenCode](providers/opencode.md), [Anthropic](providers/anthropic.md), [OpenAI](providers/openai.md), [Google](providers/google.md).

## Flow & limits

Investigate -> group & sequence -> assign model -> brief -> `CHECKPOINT <sha>`/`DONE`/`BLOCKED` -> review -> integrate to `<base-branch>` -> CI. Continuous tracks pipeline parallel reviews of immutable `<accepted>..<sha>` ranges (or `<base-branch>..<sha>` before first accept) while workers append fixes as new commits. Parallel agents use separate Git worktrees from `origin/<base-branch>`. After a fix, check siblings via targeted grep (use `scout` only for wide/cross-repo scans).

Tool results cut at 400 lines or 8,000 bytes (context limits in [shared](rules/shared.md)). Roles are guard rails; CI, review, and explicit approval protect the repository.
