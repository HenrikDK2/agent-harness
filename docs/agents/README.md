# Agent guide

For `lead`; other roles skip this page. Agent instructions live in the global `agent-harness` checkout (`docs/agents/`).

## Roles

Roles and their default [routing](rules/token-quality.md):

- [lead](roles/lead.md), 4: planning, coarse grouping, briefs, escalation, integration, reporting.
- [worker](roles/worker.md), 3: cohesive implementation.
- [reviewer](roles/reviewer.md), [by risk](rules/token-quality.md#2-reviewer-routing): independent batch review.
- [runner](roles/runner.md), 1: warm-workspace integration checks, compiled tests, benchmarks, rebases/merges.
- [scout](roles/scout.md), 1: read-only primary-source lookups; 3 to disprove a claim.

## Index

- **Rules:** [shared](rules/shared.md), [checks](rules/checks.md) (what to rerun), [planning](rules/planning.md) (grouping), [escalation-and-gating](rules/escalation-and-gating.md) (rejects, wave gates), [token-quality](rules/token-quality.md) (bands), [doc-audit](rules/doc-audit.md) (documentation policy), [rust](rules/rust.md) (Rust repos only), [cloud](rules/cloud.md) (cloud sessions only), [cloud-worker](rules/cloud-worker.md).
- **Checklists:** [code rules](checklists/code.md), [api-design](checklists/api-design.md), [failure checklists](checklists/README.md), [common rejects](checklists/rejects.md).
- **Workflows** (only when the user asks): [Refactor](workflows/refactor.md), [Reference Matching](workflows/reference-matching.md).
- **Providers:** [OpenCode](providers/opencode.md), [T3 Code](providers/t3code.md), [Anthropic](providers/anthropic.md), [OpenAI](providers/openai.md), [Google](providers/google.md).

## Flow

1. The lead [groups work](rules/planning.md) and writes [briefs](roles/lead.md).
2. Workers implement in separate Git worktrees from `origin/<base-branch>`.
3. The lead integrates each batch into one commit for [review](roles/lead.md#review--integrate).
4. A warm runner [gates the candidate](rules/escalation-and-gating.md#wave-gating--fixes) before the lead lands it.

Roles are guard rails; CI, review and explicit approval protect the repository.
