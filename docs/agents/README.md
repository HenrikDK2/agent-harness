# Agent guide

For `lead`; other roles skip this page. All agent instructions live in `.agent-harness/docs/agents/` (`docs/agents/` inside the harness repo).

## Roles (`roles/`)

| Role | Default band | Use for |
| --- | --- | --- |
| [lead](roles/lead.md) | 4 | Planning, coarse grouping, briefs, escalation, integration, reporting |
| [worker](roles/worker.md) | 3 | Cohesive implementation |
| [reviewer](roles/reviewer.md) | 3 | One-pass diff review (`ACCEPT` / `SOURCE_ACCEPT` / `REJECT` / `ESCALATE BAND` / `ESCALATE EVIDENCE`), never by the author |
| [runner](roles/runner.md) | 1 | Warm-workspace integration checks, compiled tests, benchmarks, rebases/merges |
| [scout](roles/scout.md) | 1 | Read-only primary-source lookups; band 3 to disprove a claim |

The [band](rules/token-quality.md#1-bands) sets model and effort for every role. The lead picks it per task by judging difficulty and risk; the default applies only when a brief names none. **Security work always runs at high** (band 4 or above).

## Structure

- **Rules:** [shared](rules/shared.md), [shared-shell](rules/shared-shell.md) (old installs), [cloud-worker](rules/cloud-worker.md), [planning](rules/planning.md), [token-quality](rules/token-quality.md), [doc-audit](rules/doc-audit.md), [cloud](rules/cloud.md) (cloud sessions only).
- **Checklists:** [code rules](checklists/code.md), [failure checklists](checklists/README.md), [common rejects](checklists/rejects.md).
- **Workflows:** [Bugs & Performance](workflows/bugs-and-perf.md), [Architecture Drift & Duplication](workflows/architecture-drift.md), [Dev Loop Speed](workflows/dev-speed.md).
- **Providers:** [OpenCode](providers/opencode.md), [Anthropic](providers/anthropic.md), [OpenAI](providers/openai.md), [Google](providers/google.md).

## Flow & limits

1. Group into cohesive batches of 5–8 items per worker, pick the band, write the brief.
2. Workers run focused checks, append fixes as new commits and report `CHECKPOINT <sha>` (midpoint of 5–8 items), `DONE` or `BLOCKED`. Parallel writers use separate Git worktrees from `origin/<base-branch>`.
3. Reviewers audit immutable `<accepted>..<sha>` diffs in parallel, without cold-building.
4. `lead` lands each accepted branch on review alone; a clean merge keeps the `ACCEPT`.
5. After the wave, a warm `runner` gates `<base-branch>`; one fix pass, then push.

Tool results are cut at 400 lines or 8,000 bytes, diffs at 20,000 (context limits in [shared](rules/shared.md)). Roles are guard rails; CI, review and explicit approval protect the repository.
