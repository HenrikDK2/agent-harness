# agent-harness

Personal global rules, skills, and bounded CLI tools for coding agents, wired via dotfiles.

- **Rules & workflows** (`docs/agents/`): role prompts, checklists, workflows, and provider model maps.
- **`agent` CLI** (`bin/agent`): bounded `read`, `find`, and `outline` (400 lines / 8 KB cap), plus `harness` (`sync`, `guard`, `doctor`, `check-paths`).
- **Skills** (`skills/`): reusable skills such as `/grill-me`.
- **Optional per-project bindings:** [AGENTS.md.template](AGENTS.md.template).

## Cloud VMs

For Claude Code, Gemini/Antigravity, or Codex cloud setup scripts:

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/cloud-setup.sh | sh
```

### Codex Cloud

Run setup before opening a new session. Run it from `/workspace` to install instructions there too, for hosts that start above multiple repositories. Setup updates its marked block in `$CODEX_HOME/AGENTS.md` (default `~/.codex/AGENTS.md`), migrates the original two-line header and preserves other instructions. It skips symlinked files with a warning.

`agent harness doctor` reports `codex=managed` when the global markers are present, `absent` for a missing file and `unmanaged` otherwise. This checks installation only. In a fresh task, verify that the [lead](docs/agents/roles/lead.md) dispatches a scout, workers, a reviewer and a runner. Instructions cannot grant tools or enforce permissions.

## Docs

- [Agent guide](docs/agents/README.md)
- [CLI guide](docs/guides/agent/README.md)
- [All docs](docs/README.md)

## License

[PolyForm Noncommercial License 1.0.0](LICENSE) — Copyright (c) 2026 HenrikDK2
