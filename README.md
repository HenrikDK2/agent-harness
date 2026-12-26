# agent-harness

Personal global rules, skills, and bounded CLI tools for coding agents, wired via dotfiles.

- **Rules & workflows** (`docs/agents/`): role prompts, checklists, workflows, and provider model maps.
- **`agent` CLI** (`bin/agent`): bounded `read`, `find`, and `outline` (400 lines / 8 KB cap), plus `harness` (`sync`, `guard`, `doctor`, `check-paths`).
- **Skills** (`skills/`): reusable skills such as `/grill-me`.
- **Cloud VMs** (`cloud-setup.sh`): one-liner for Claude Code / Codex cloud setup scripts (`curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/cloud-setup.sh | sh`).
- **Optional per-project bindings:** [AGENTS.md.template](AGENTS.md.template).

## Docs

- [Agent guide](docs/agents/README.md)
- [CLI guide](docs/guides/agent/README.md)
- [All docs](docs/README.md)

## License

[PolyForm Noncommercial License 1.0.0](LICENSE) — Copyright (c) 2026 HenrikDK2
