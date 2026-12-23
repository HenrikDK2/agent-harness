# agent-harness

Shared rules for coding agents. Set them up once, then add your own project rules in `AGENTS.md`.

## Install

Run this from the root of your Git repo:

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh
```

For OpenCode, replace `| sh` with `| sh -s -- --opencode` to install its config, plugin and [`/grill-me`](skills/grill-me/SKILL.md) command too.

Open `AGENTS.md` and fill in the project details, including how to build and test. Put local rules there instead of editing `.agent-harness/`.

To update:

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh -s -- --update
```

Use the current installer directly, including on `ce10b20`: the old updater keeps running its original code after pulling. Startup fetches updates; only explicit installation advances the checkout. The installer migrates stock OpenCode config, checks the installed files with `.agent-harness/bin/harness-doctor`, reports the checkout SHA and then retires a generated `bin/peek`.

If verification fails, keep custom shims and stricter denials, reconcile the reported differences and rerun the same update. Check the doctor output before restarting OpenCode. Source archives lack a verifiable SHA.

## How it works

The installer adds the shared rules under `.agent-harness/`. Agents read those rules alongside yours. In Claude Code, hooks also repeat the [quiet rule](docs/agents/rules/shared.md) (no chatter between tool calls) to the lead and every sub-agent, and one refuses [lookups written as `grep` or `cat`](docs/guides/agent/lookups.md#claude-code). For larger tasks, a lead agent plans the work, workers make changes, and separate agents review and test them. The lead judges how hard and risky each task is and picks the [model and effort](docs/agents/rules/token-quality.md#1-bands) to match. New features start with a list of [edge cases](docs/agents/checklists/code.md), and each one is tested.

Claude Code itself asks for a progress note after a few silent tool calls. The rule tells agents to stay silent anyway, but some models still talk. To stop the asking, add this to `~/.claude/settings.json`, or set the variable in your shell before starting Claude Code:

```json
{ "env": { "CLAUDE_CODE_SILENT_TURN_REMINDER_TURNS": "1000000" } }
```

This variable is undocumented and may change. The same entry in a project's `.claude/settings.json` has no effect. For cloud sessions, you can only add it by hand in the environment's settings, and the cloud may ignore it (untested).

The shared rules assume compaction at 200k tokens. The OpenCode plugin does that (90k for Haiku). For Claude Code the installer sets a 200k window, sub-agents included, with no lower one for Haiku. Compaction starts within the window, near 167k in our check. `CLAUDE_CODE_AUTO_COMPACT_WINDOW` ([docs](https://code.claude.com/docs/en/env-vars)) overrides it.

### Claude Code token settings

The installer also writes these to `.claude/settings.json`. Commit the file so that clones and cloud sessions get them. Other agents are unaffected.

| Setting | Effect |
| --- | --- |
| `skillListingMaxDescChars: 120` | Cuts each skill description in the listing to 120 characters |
| `disableClaudeAiConnectors: true` | No claude.ai connectors, such as Hugging Face or Claude Docs |
| `enableArtifact: false` | No Artifact tool |
| `enableWorkflows: false` | No dynamic workflows |
| `autoCompactWindow: 200000` | Compacts within 200k tokens |
| `env.CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH: 2` | A worker may start its research sub-agent |
| `permissions.deny` | No `mcp__claude-artifacts`, `mcp__plugin_claude-platform_docs`, `mcp__easel`, `NotebookEdit` (notebook editing), `WrapUp` (the next-step buttons in cloud sessions), or the cloud tools for scheduled tasks (`send_later` stays) and for connecting your own computer |

At the start of a session this used 16,339 tokens instead of 25,026; the skill cap alone gave 20,367. Measured with Claude Code 2.1.357, one `claude -p` turn, Sonnet, in an empty folder. Your numbers depend on your connectors, plugins and skills.

The installer also adds `.claude/agents/reviewer.md`, `scout.md` and `runner.md`: sub-agents with few tools that read their own rules. Existing files are kept. In one headless probe (Haiku, empty project) they started at about 4,000 to 4,800 tokens, `general-purpose` at 16,500.

To turn something back on for one project:

- Skill descriptions, workflows or the window: set the value in `.claude/settings.local.json`, which only you get. `/autocompact` does not override the project's window.
- Connectors or artifacts: change the value in `.claude/settings.json`. A `true` for `disableClaudeAiConnectors` or a `false` for `enableArtifact` there cannot be overridden elsewhere.
- A denied tool: remove its line from `.claude/settings.json`. Deny lists from all files add up.

An edited `.claude/settings.json` is never overwritten. It gains only the [lookup hook](docs/guides/agent/lookups.md#claude-code); the install names the other settings it lacks, which you copy in yourself.

In cloud sessions ([docs](https://code.claude.com/docs/en/settings#settings-in-cloud-sessions)), `disableClaudeAiConnectors` does not remove the connectors that the cloud passes in; turn those off on claude.ai. A session with several repositories, or a thread in a claude.ai project, does not read these settings.

You can also ask for a [bug and performance pass](docs/agents/workflows/bugs-and-perf.md), an [architecture check](docs/agents/workflows/architecture-drift.md), or a [faster build and test loop](docs/agents/workflows/dev-speed.md). These run only when requested.

### Cloud sessions

The startup hook detects Claude Code cloud sessions. There, large tasks and slow test runs get [their own cloud VM](docs/agents/rules/cloud.md); lookups, reviews and small fixes stay in the lead's VM. Locally, every sub-agent runs as usual and startup adds no cloud line.

Set `HARNESS_CLOUD=1` to turn this on with another provider, or `HARNESS_CLOUD=0` to turn it off. Another provider needs its own tool for starting cloud agents and must pass the hook's output to the agent; neither is tested outside Claude Code. OpenCode always uses ordinary sub-agents.

If you installed before this feature, add "cloud workers push only their briefed branch" to the push rule in your `AGENTS.md`. `--update` also upgrades an unchanged `.claude/settings.json`: it adds the token settings, its startup hook fetches `.agent-harness/`, which cloud clones leave empty, a sub-agent hook repeats the quiet rule, a lookup hook is added, and more tools are denied. Commit that file, `.claude/agents/` and the new harness pin. Custom files are kept and reported; a custom settings file gains the lookup hook alone.

If you installed before branches landed on review alone, change `checks/CI` to `full gate` in that push rule. To sort new gate failures from old ones, also add the `<failed-tests>` and `<rerun-cmd>` rows from [the template](AGENTS.md.template).

An edited `.opencode/opencode.jsonc` is kept. To let workers research, add `{ "action": "subagent", "resource": "scout", "effect": "allow" }` after the worker's subagent deny, and `"experimental": { "subagent_depth": 2 }` at the top level.

A cloud session may be refused when it deletes branches on GitHub. Clear landed ones from your own machine with `bin/branch prune-remotes`.

See [bin/agent](docs/guides/agent/README.md) for search and test logs, [docs](docs/README.md) for the full guide and [installer options](install.sh) for global setup.

Copyright (c) 2026 HenrikDK2 · [PolyForm Noncommercial License 1.0.0](LICENSE)
