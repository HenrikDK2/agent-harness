# Agent guide

For `lead`; other roles skip this page. Agent instructions live in `.agent-harness/docs/agents/` (`docs/agents/` in this repo).

## Roles

Each role with its default [band](rules/token-quality.md#1-bands):

- [lead](roles/lead.md), 4: planning, coarse grouping, briefs, escalation, integration, reporting.
- [worker](roles/worker.md), 3: cohesive implementation.
- [reviewer](roles/reviewer.md), 3: one-pass diff review (`ACCEPT` / `SOURCE_ACCEPT` / `REJECT` / `ESCALATE BAND` / `ESCALATE EVIDENCE`), never by the author.
- [runner](roles/runner.md), 1: warm-workspace integration checks, compiled tests, benchmarks, rebases/merges.
- [scout](roles/scout.md), 1: read-only primary-source lookups; 3 to disprove a claim.

## Index

- **Rules:** [shared](rules/shared.md), [checks](rules/checks.md) (what to rerun), [planning](rules/planning.md) (grouping, verification), [token-quality](rules/token-quality.md) (bands), [doc-audit](rules/doc-audit.md) (documentation policy), [cloud](rules/cloud.md) (cloud sessions only), [cloud-worker](rules/cloud-worker.md), [shared-shell](rules/shared-shell.md) (old installs).
- **Checklists:** [code rules](checklists/code.md), [failure checklists](checklists/README.md), [common rejects](checklists/rejects.md).
- **Workflows** (only when the user asks): [Bugs & Performance](workflows/bugs-and-perf.md), [Architecture Drift & Duplication](workflows/architecture-drift.md), [Dev Loop Speed](workflows/dev-speed.md), [Pause & Handoff](workflows/pause-and-handoff.md).
- **Providers:** [OpenCode](providers/opencode.md), [Anthropic](providers/anthropic.md), [OpenAI](providers/openai.md), [Google](providers/google.md).

## Flow

1. The lead [groups work](rules/planning.md) and writes [briefs](roles/lead.md).
2. Workers implement in separate Git worktrees from `origin/<base-branch>`.
3. Reviewers audit immutable diffs in parallel; the lead lands each accepted branch.
4. A warm runner [gates the wave](rules/planning.md#verification-and-fixes); one fix pass, then push.

Roles are guard rails; CI, review and explicit approval protect the repository.
