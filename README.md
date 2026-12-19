# agent-harness

Reusable multi-agent coding harness built around **three-band cascade routing**, strict role separation, short cache-friendly prompts, failure checklists, an OpenCode observation-masking/compaction plugin, and a standalone per-branch JSON ledger.

## Three-band cascade routing

| Band | Roles | Use for |
| --- | --- | --- |
| **Band 1** (cheapest) | `runner`, `scout`, `reviewer-docs` | Mechanical edits, post-ACCEPT rebases, clean merges, gate reruns, lookups, docs-only work |
| **Band 2** (middle) | `worker`, `worker-big`, `researcher`, `reviewer-light` | Standard bugs, performance fixes, scoped validation/cap fixes, small reviews, non-security delta re-reviews |
| **Band 3** (top) | `worker-top`, `reviewer`, `lead` | Complex security boundaries, concurrency/flaky-timing/crafted-input fixes, security reviews, takeovers after a 2nd reject |

Full routing, design-gate, cache, and Rule-of-Two rules live in [docs/agents/rules/token-quality.md](docs/agents/rules/token-quality.md).

## Layout

```text
AGENTS.md.template            Starter root instructions (copy to AGENTS.md and customize)
bin/
  branch                      Standalone POSIX JSON ledger & telemetry CLI
.opencode/
  opencode.jsonc              OpenCode agent definitions, permissions, and prompt composition
  compact/                    Quantized masking, output archival, loop guard, 200k compaction plugin
docs/agents/
  README.md                   Role table, structure, and flow overview
  rules/                      shared, shared-shell, token-quality, doc-audit
  roles/                      lead, worker, runner, scout, researcher, reviewer, reviewer-light, reviewer-docs
  providers/                  anthropic, openai, google, opencode model/setup mappings
  checklists/                 README, hostile-input, performance, rejects
```

## Using Across All Setups

### 1. Git submodule (per-repo synced)

Pin a version per repository and pull upstream updates intentionally:

```sh
git submodule add https://github.com/HenrikDK2/agent-harness.git .agent-harness
# Update later:
git submodule update --remote .agent-harness
```

(You can also copy the files directly or use `git subtree add --prefix=.agent-harness https://github.com/HenrikDK2/agent-harness.git main --squash`.)

### 2. Global clone (shared across all local repos)

Keep a single checkout for machine-wide rules, roles, and provider tables:

```sh
git clone https://github.com/HenrikDK2/agent-harness.git ~/.config/agent-harness
# Update later:
git -C ~/.config/agent-harness pull --ff-only
```

### 3. OpenCode

Copy `.opencode/` into your repo (or point `{file:...}` paths in `.opencode/opencode.jsonc` at `.agent-harness/docs/agents/...` or `~/.config/agent-harness/docs/agents/...`). OpenCode loads `.opencode/opencode.jsonc` and the `./compact` plugin automatically.

### 4. Claude Code / Codex / Cursor / other `AGENTS.md` tools

Copy `AGENTS.md.template` to `AGENTS.md` in your repo, customize placeholders, and point its startup links at `.agent-harness/docs/agents/` (or `~/.config/agent-harness/docs/agents/`). For Claude Code, symlink `CLAUDE.md -> AGENTS.md` (or add `.claude/CLAUDE.md` containing `@../AGENTS.md`).

### 5. Antigravity / remote cloud agents

Attach `HenrikDK2/agent-harness` as a project resource (or clone it into the workspace) and run `git pull --ff-only origin main` at session start so upstream updates apply immediately.

### 6. Updating & layering

Keep **shared** rules, role prompts, provider mappings, and cross-cutting checklists in `agent-harness` — pull updates via submodule update or `git pull --ff-only`. Keep **repo-specific** architecture notes, `<verify-cmd>` wrappers, protected-file lists, and domain checklists (e.g. UI, protocol, DB) in the host repo's `AGENTS.md` and `docs/agents/checklists/` so upstream pulls never overwrite local rules.

## Quickstart

1. **Customize `AGENTS.md`**: replace `<project>`, `<verify-cmd>`, `<base-branch>`, `<architecture-doc>`, and protected-file paths with your repository's values.
2. **Pick a provider**: `.opencode/opencode.jsonc` defaults to the Anthropic mapping; swap model IDs using [docs/agents/providers/anthropic.md](docs/agents/providers/anthropic.md), [openai.md](docs/agents/providers/openai.md), or [google.md](docs/agents/providers/google.md).
3. **Wire project gates**: replace `<project-gate>` / `<verify-cmd>` in `docs/agents/roles/` and `docs/agents/rules/` with your real formatter, lint, and test commands (optionally add thin runner/search wrapper scripts).
4. **Track branches with `bin/branch`**:

```sh
bin/branch init "fix: reject oversized frames" "<verify-cmd>" hostile-input
bin/branch contract "parse(buf: &[u8]) -> Result<Frame, Err>" "empty; truncated; cap+1" "ipc::read_frame"
bin/branch round reviewer ACCEPT "all 3 failure modes tested"
bin/branch status
bin/branch metrics
```

5. **Run OpenCode tests**: `node --test .opencode/compact/logic.test.ts`.
6. **Add domain checklists**: keep `docs/agents/checklists/rejects.md` <=15 cross-cutting items and add focused sibling checklists in your host repo for your stack (UI, protocol, database, etc.).

## License

[MIT](LICENSE)
