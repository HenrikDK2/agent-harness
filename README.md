# agent-harness

Minimal rules, cache hygiene, and bounded lookup CLI for coding agents.

- **[`AGENTS.md`](AGENTS.md)**: compact self-contained ruleset (≤ 1,000 chars) covering tool enforcement, tiered model selection (no hardcoded model names), cache hygiene, performance benchmarking, and engineering discipline.
- **[`bin/agent`](bin/agent)**: bounded `files`, `read`, `find`, and `outline` (400 lines / 8,000 bytes), plus `agent harness guard` (`PreToolUse` Bash hook blocking raw `cat`/`head`/`tail`/`sed -n`/`grep`/`rg`/`git grep`/Python file readers, forced pushes, `rm -r` on wildcards, git commands that take away unsaved work, and edits outside of an agent's own copy), `agent harness check` (flags stray scratch files, `time.sleep` in tests, and newly invented env vars), and `agent harness doctor`.
- **[`agent task`](lib/task/)**: work without supervision, in any language. See below.
- **[`cloud-setup.sh`](cloud-setup.sh)**: installs on a cloud VM. See below.
- **[`.codex/config.toml`](.codex/config.toml)**: Codex compaction/cache window settings.
- **[`skills/`](skills/)**: help for work that comes back often. See below.

## Install

`agent` is one static program (x86_64 and aarch64) that needs only git and your project's shell. On a cloud VM:

```sh
curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/cloud-setup.sh | sh
```

It downloads that file from the latest release, checks its sha256, puts it at `~/.local/bin/agent` and runs `agent harness hooks`. That one command sets up every app from what the program carries: the hooks, Claude's settings (yours stay), the skills and the rules in `CLAUDE.md`, `GEMINI.md` and Codex's `AGENTS.md`. In a container that has the program, it is all that is needed.

On the computer where the harness is worked on, `tests/ship` tests the last commit with a quick build, builds the optimized program once, releases it and makes it live. A NixOS config that installs the harness from its flake input builds the program like this, which works with the older sources too:

```nix
  harnessSrc = inputs.agent-harness;
  # The source with the program built into it as bin/agent. An older source has a bin/agent of its own.
  harness =
    if !builtins.pathExists "${harnessSrc}/package.nix" then harnessSrc
    else pkgs.runCommand "agent-harness" { } ''
      cp -r ${harnessSrc} $out
      chmod -R u+w $out
      mkdir -p $out/bin
      cp ${(import "${harnessSrc}/package.nix" { inherit pkgs; }).program}/bin/agent $out/bin/agent
    '';
```

and uses `${harness}` for `bin/agent` and for `xdg.configFile."agent-harness".source`.

## Quick usage

```sh
agent files src -g '*.rs'
agent find -e 'fn render' -e 'fn draw' src -g '*.rs'
agent outline src/lib.rs src/main.rs
agent read src/lib.rs 12-36 80-95
agent read src/lib.rs:12-36 src/main.rs:1-20
agent task
agent harness guard
agent harness check
agent harness doctor
agent usage   # what each provider has left of its week and its 5 hours, and which one works next
```

## Work without supervision

`agent task` is the only command to remember. It always prints the exact next step for whoever runs it.

```sh
cd my-project
agent task init                 # once: writes .agent.toml and stops agents from changing main directly
```

Then tell any agent, in your own words: **"Run `agent task` and do what it prints. I want ..."**

| Who | Does | Cannot |
| --- | --- | --- |
| Lead | Writes down your words, looks into the project and turns them into a brief that agents can work with, chooses for each task the way of working that fits, starts workers, and every 20 minutes, when anything changed, tells you in a few lines and pictures how it goes, also of work on its way: the computer gathers it. Never tests, so it has time for you | Count a worker's report as done |
| Worker | One task in its own copy of the code. Shows the problem, fixes it, shows it again, lands it | Reach main with a new problem or a failing proof |
| Judge | One shared agent. Holds the result against your words. Looks at what people see before it is built, stage by stage, and at the rest after it has landed, so nobody waits | Judge its own work, or raise old issues late |

**Each kind of work has its own way**

The lead gives every task a kind, and nothing starts without one. A kind is one short file in [`workflows/`](workflows/): when to use it, how to work, how it is judged. The lead chooses the model by how hard the one task is: the cheapest that can do it, and a step up only after a failure. The files name no project, language or tool.

| Kind | For | The judge looks |
| --- | --- | --- |
| `plan` | A wish too large or vague for one worker: becomes a list of tasks, each with its kind | At the plan |
| `answer` | Finding out why, whether or how, before anything is made | At the answer |
| `small` | Anything simple, whatever it is about: deleting, moving, a typo, a setting | Never. The checks do |
| `fix` | What should work and does not | Before it is built |
| `feature` | A command, an API, a service, a rule | Before it is built |
| `screen` | A page, an app window, a form | Before it is built: layout, use, finish |
| `art` | A model, a texture, a drawing, a place, a motion | Before it is built: a small trial of the tools, the bare outline, then the parts, then the surface. Always beside a picture |
| `speed` | Faster, smaller, cheaper, same result | Before it is built |
| `rework` | Other code, same behaviour | Before it is built |
| `text` | Words that people read | Before it is built |

With stages, every stage gets a look of its own, and nobody can skip one. The judge names at most three issues, only of the stage it looks at. So nobody polishes details of something that has the wrong form, and reaching the next stage is progress, not a failed try. Only what the judge accepted is built and put on main.

To change how a kind of work is done, edit its file. To add one, add a file.

**What does not meet your standard does not get in.** Nothing lands before a judge said yes to it. List what people see, such as models, pictures and styles, as `seen` in `.agent.toml`. A change there, whatever kind of task it is, needs pictures and a yes from two judges, who do not know of each other's. In a finished picture they judge all that is in it against what you always want, not only what was changed, and "it was like that before" is no excuse. The computer puts what was accepted last beside it, and what does not look as if it belongs there is refused. Each has to name the weakest thing in it before a yes counts. Changed after the yes? Then they look again.

**A short wish is enough.** "Improve build time, and test time" says little to a worker, and agents do weak work with weak directions. So nothing that is more than `small` starts on one line: the lead first writes a brief: what you want to reach, every part it covers, how it is now, how good it has to be and what must stay. The command refuses a brief that lacks a part, or that names nothing that is really in the project. Your words stay as you wrote them and count above that, and the judge holds the result against both.

**A picture can be for the mood alone.** After `agent task feel PICTURE|FOLDER`, nobody matches it.

**What has to look real is held against a real photo** (`--photo URL`). Until one thing was accepted as real, nothing else that is drawn starts.

**When things go wrong**

| What happens | What `agent task` does |
| --- | --- |
| An agent stops, crashes or loses its memory | The list is on disk. `agent task` prints where it was. After two silent hours another worker continues the same work |
| The same thing fails twice | Demands a written reason and a new approach, and asks for a stronger model |
| It fails four times | Refuses more tries until the missing part exists as its own task, or you choose |
| A worker has a question | The lead decides it. Only a login, money, publishing, deleting, your own open files, or a wish that nothing tells goes to you, once and in one message. All other work continues. |
| You are away for hours | A question holds up only its own task. The app wakes the lead every 20 minutes |
| You say it is still wrong | `agent task tell ID "..."` reopens it, first in line |
| Main was already broken | Blames a change only for new problems, and adds a task to repair main |
| Your unsaved edits are in the way | Finished work waits, tells you which files, and lands when you say that you committed them |
| The way of working is the problem | Slow or flaky checks, conflicts, vanished workers and many rejections become a task by themselves, one at a time |
| You open a new thread | "You are the manager" is enough. The goal, how you always want it and all work are in the list, not in a conversation |
| Everything is done, but not your goal | Compares the project with the goal and adds what is missing |
| You say stop | `agent task pause "..."`. Nothing new starts, and the builder stops too |

Settings are a few lines in `.agent.toml`. The list, logs and `results.html` are in `.git/agent/`. To turn it off, run `git rm .agent.toml` and commit, then delete `.git/agent/settings.toml` and `.git/hooks/reference-transaction`. `daily` is a larger check that `agent task` itself runs once a day in the background. No agent is needed for that, and only what it finds becomes a task. Work under `direct` folders does not wait for other work to land, and the other way round. Only `daily` checks the two together. Each worker has its own copy of the code. Builds and test output there are deleted once they pass `cache_gb` (10), and so are its scratch files when its task ends.

**Does your check take minutes?** Set `queue = true`. `agent task done` then only hands the work in, and its worker is free at once. One builder in the background checks all waiting work together, so ten tasks need one build, and puts each on main as its own commit. When something breaks, it splits the group until it knows whose it is. That task goes back to a worker with the error, and the rest lands. Only work that changes the check itself goes before the rest, by itself. Only the builder runs the whole check. It sets `AGENT_BUILDER=1`, so a project where workers compile too can let the builder go first.

## Skills

Agents load one only when the work calls for it. You can also ask for one by name.

| Skill | For |
| --- | --- |
| `grill-me` | Talk an idea through, one sharp question at a time |
| `goal-prompt` | Write a prompt that lets an agent work on a goal for a long time by itself |
| `handoff` | `/handoff` (in Codex: `$handoff`) gives the project to a new manager in a new thread. You do nothing |

## Reusable evaluation suite (2 + 2 agents)

```sh
./tests/check-harness
./tests/ship     # in the background: builds and tests the last commit in a copy, pushes and releases it and makes it live on this computer
python3 tests/eval_suite.py setup  --out /tmp/harness-eval
python3 tests/eval_suite.py verify --out /tmp/harness-eval
python3 tests/eval_suite.py clean  --out /tmp/harness-eval
```

## License

[PolyForm Noncommercial License 1.0.0](LICENSE) — Copyright (c) 2026 HenrikDK2
