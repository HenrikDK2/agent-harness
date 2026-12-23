# Documentation index

Top-level index (`<docs-index>`) for `agent-harness` documentation.

- [bin/agent](guides/agent/README.md): local search, [capture](guides/agent/capture.md), [cache and cost](guides/agent/cache.md), [open parity table](guides/agent/parity.md), [replays](guides/agent/replay.md).
- [Performance invariants](architecture/performance-invariants.md)

## Agent harness (`agents/`)

- **[Agent guide](agents/README.md):** role matrix, workflow, and hard limits.
- **Rules (`agents/rules/`):** [shared](agents/rules/shared.md), [shared-shell](agents/rules/shared-shell.md), [cloud-worker](agents/rules/cloud-worker.md), [planning](agents/rules/planning.md), [token-quality](agents/rules/token-quality.md), [doc-audit](agents/rules/doc-audit.md), [cloud](agents/rules/cloud.md).
- **Roles (`agents/roles/`):** [lead](agents/roles/lead.md), [worker](agents/roles/worker.md), [reviewer](agents/roles/reviewer.md), [runner](agents/roles/runner.md), [scout](agents/roles/scout.md).
- **Checklists (`agents/checklists/`):** [index](agents/checklists/README.md), [code](agents/checklists/code.md), [rejects](agents/checklists/rejects.md), [performance](agents/checklists/performance.md), [hostile-input](agents/checklists/hostile-input.md), [agent-api](agents/checklists/agent-api.md), [api-trial](agents/checklists/api-trial.md), [sota-audit](agents/checklists/sota-audit.md), [reference-parity](agents/checklists/reference-parity.md).
- **Workflows (`agents/workflows/`):** [bugs-and-perf](agents/workflows/bugs-and-perf.md), [architecture-drift](agents/workflows/architecture-drift.md), [dev-speed](agents/workflows/dev-speed.md).
- **Providers (`agents/providers/`):** [OpenCode](agents/providers/opencode.md), [Anthropic](agents/providers/anthropic.md), [OpenAI](agents/providers/openai.md), [Google](agents/providers/google.md).

See the [project README](../README.md) for installation.
