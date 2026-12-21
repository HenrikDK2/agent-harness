# Agent guide

For `lead`; other roles skip this page. All agent instructions live inside `.agent-harness/docs/agents/` (or `docs/agents/` inside the harness repo).

## Roles (`roles/`)

| Role | Default | Use for |
| --- | --- | --- |
| [lead](roles/lead.md) | Band 3 | Planning, coarse grouping, briefs, escalation, integration, reporting |
| [runner](roles/runner.md) | Band 1 | Warm-workspace integration checks, compiled tests, benchmarks, mechanical/config/docs batches, rebases/merges |
| [scout](roles/scout.md) | Band 1 | Read-only primary-source lookups; Band 2 disconfirming research |
| [worker](roles/worker.md) | `2-lite` or Band 2 | Cohesive implementation; select the tier with the [routing rules](rules/token-quality.md#1-three-band-cascade-routing) |
| [worker-big](roles/worker.md) | Band 3 | **Closed allowlist only:** `ambiguous`, `sprawling` (coupled semantic logic), `security` (incl. data-loss/persistence), `concurrency`, `sota-audit` (`#xhigh`), `perceptual-ref`, `takeover` (capability/design limit) |
| [reviewer](roles/reviewer.md) | Band 2 | **Default for reviews:** one-pass diff review (`ACCEPT` / `SOURCE_ACCEPT` / `REJECT` / `ESCALATE BAND` / `ESCALATE EVIDENCE`); Band 1 docs/fmt/lint-only; `2-lite` mechanical diffs; Band 3 closed allowlist |

Effort follows the role, chosen Band, and provider tables; **security work always runs at high**.

## Structure

- **Rules:** [shared](rules/shared.md), [shared-shell](rules/shared-shell.md), [planning](rules/planning.md), [token-quality](rules/token-quality.md), [doc-audit](rules/doc-audit.md).
- **Checklists:** [failure checklists](checklists/README.md), [common rejects](checklists/rejects.md).
- **Workflows:** [Bugs & Performance](workflows/bugs-and-perf.md), [Architecture Drift & Duplication](workflows/architecture-drift.md), [Dev Loop Speed](workflows/dev-speed.md).
- **Providers:** [OpenCode](providers/opencode.md), [Anthropic](providers/anthropic.md), [OpenAI](providers/openai.md), [Google](providers/google.md).

## Flow & limits

Group into large cohesive batches -> assign band & brief -> `CHECKPOINT <sha>` (~5–8 items) / `DONE` / `BLOCKED` -> parallel diff-only `reviewer` -> batched warm-build `runner` -> land exact accepted SHA -> CI before `main`. Workers stay on `<10 s` non-compiling checks and append fixes as new commits; reviewers audit immutable `<accepted>..<sha>` ranges without cold-building; one integrator assembles and verifies the combined candidate in the warm workspace. Parallel writers use separate Git worktrees from `origin/<base-branch>`.

Tool results cut at 400 lines or 8,000 bytes (context limits in [shared](rules/shared.md)). Roles are guard rails; CI, review, and explicit approval protect the repository.
