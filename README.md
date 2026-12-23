# agent-harness

Shared rules for coding agents. Set them up once, then add your own project rules in `AGENTS.md`.

## Install

Run this from the root of your Git repo:

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh
```

For OpenCode, replace `| sh` with `| sh -s -- --opencode` to install its config and plugin too.

Open `AGENTS.md` and fill in the project details, including how to build and test. Put local rules there instead of editing `.agent-harness/`.

To update:

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/install.sh | sh -s -- --update
```

Use the current installer directly, including on `ce10b20`: the old updater keeps running its original code after pulling. Startup fetches updates; only explicit installation advances the checkout. The installer migrates stock OpenCode config, checks the installed files with `.agent-harness/bin/harness-doctor`, reports the checkout SHA and then retires a generated `bin/peek`.

If verification fails, keep custom shims and stricter denials, reconcile the reported differences and rerun the same update. Check the doctor output before restarting OpenCode. Source archives lack a verifiable SHA.

## How it works

The installer adds the shared rules under `.agent-harness/`. Agents read those rules alongside yours. In Claude Code, hooks also repeat the [quiet rule](docs/agents/rules/shared.md) (no chatter between tool calls) to the lead and every sub-agent. For larger tasks, a lead agent plans the work, workers make changes, and separate agents review and test them. The lead judges how hard and risky each task is and picks the [model and effort](docs/agents/rules/token-quality.md#1-bands) to match. New features start with a list of [edge cases](docs/agents/roles/worker.md#rules), and each one is tested.

Claude Code itself asks for a progress note after a few silent tool calls. The rule tells agents to stay silent anyway, but some models still talk. To stop the asking, add this to `~/.claude/settings.json`, or set the variable in your shell before starting Claude Code:

```json
{ "env": { "CLAUDE_CODE_SILENT_TURN_REMINDER_TURNS": "1000000" } }
```

This variable is undocumented and may change. The same entry in a project's `.claude/settings.json` has no effect. For cloud sessions, you can only add it by hand in the environment's settings, and the cloud may ignore it (untested).

The shared rules assume compaction at 200k tokens, which only the OpenCode plugin enforces. Claude Code compacts much later on large-context models. To compact earlier, set `CLAUDE_CODE_AUTO_COMPACT_WINDOW` (for example `200000`) in the shell, or for cloud sessions in the environment's settings. Then check where the session actually compacts, since it starts below the window at a point this harness has not measured. See [the setting's docs](https://code.claude.com/docs/en/env-vars).

You can also ask for a [bug and performance pass](docs/agents/workflows/bugs-and-perf.md), an [architecture check](docs/agents/workflows/architecture-drift.md), or a [faster build and test loop](docs/agents/workflows/dev-speed.md). These run only when requested.

### Cloud sessions

The startup hook detects Claude Code cloud sessions. There, large tasks and slow test runs get [their own cloud VM](docs/agents/rules/cloud.md); lookups, reviews and small fixes stay in the lead's VM. Locally, every sub-agent runs as usual and startup adds no cloud line.

Set `HARNESS_CLOUD=1` to turn this on with another provider, or `HARNESS_CLOUD=0` to turn it off. Another provider needs its own tool for starting cloud agents and must pass the hook's output to the agent; neither is tested outside Claude Code. OpenCode always uses ordinary sub-agents.

If you installed before this feature, add "cloud workers push only their briefed branch" to the push rule in your `AGENTS.md`. `--update` also upgrades an unchanged `.claude/settings.json`: its startup hook fetches `.agent-harness/`, which cloud clones leave empty, and a sub-agent hook repeats the quiet rule. Commit that file and the new harness pin. Custom hook files are kept and reported.

A cloud session may be refused when it deletes branches on GitHub. Clear landed ones from your own machine with `bin/branch prune-remotes`.

See [bin/agent](docs/guides/agent/README.md) for search and test logs, [docs](docs/README.md) for the full guide and [installer options](install.sh) for global setup.

Copyright (c) 2026 HenrikDK2 · [PolyForm Noncommercial License 1.0.0](LICENSE)
