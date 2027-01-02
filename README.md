# agent-harness

My own setup for coding agents. It gives them a few short rules, and it lets them work on a project by themselves while keeping the main copy safe.
It is made for me, not for general use.

## How to use it

Once in each project, run this in the project's folder:

```sh
agent task init
```

Then tell any agent:

> I want ...

Small things it does itself, in a copy of the code. Bigger ones the program bundles: small wishes about the same thing together, up to about ten, and a large one alone. One worker does a bundle. Workers only write code: one builder in the background compiles and tests for all of them at once, and tells each only of its own errors (`agent task build "COMMAND"`). It also checks finished bundles and puts them on main, and goes on when an app or a command is closed. Then the project's check runs, and another provider looks at it once. What is broken goes back, up to three tries with a stronger worker each time. Then it asks you. If a worker gives up, what it finished still goes on to main, and the rest is taken apart.

What Antigravity has of Claude's and ChatGPT's models is used before all else, as long as anything of it is left. A review still goes to another maker's model where one has room.

In T3 Code, the first `agent task` adds a second Claude entry to T3's settings, "Claude worker", which gives workers fewer tools and so starts them with fewer tokens. It is added once: switch it off or delete it there, and it stays that way.

## In a cloud session

1. Set the machine up with `curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/cloud-setup.sh | sh`
2. Once, run `agent task init` in the project and commit `.agent.toml`: a cloud clone has only what is committed.
3. Tell the agent what you want.

On such a machine nothing caps the workers: not even `workers`. Commands run without a question each, except in plan mode and where your own rules ask.

Workers share the machine of the agent that leads.

## To stop using it in a project

First close the agents working on it and run `agent task pause "stopping"`. Then, in the project's folder:

```sh
git rm .agent.toml && git commit -m "Stop using agent task"
rm .git/agent/settings.toml .git/hooks/reference-transaction
```

The task list stays in `.git/agent/`, unfinished work on the `agent-work/` branches, and the workers' copies in `~/.cache/agent-harness/`. Delete them if you no longer want them.

## What I may run myself

```sh
agent harness doctor   # is everything set up and working?
agent usage            # how much each AI provider has left, and which one works next
agent usage off Codex  # an app does not work, or is not to be used: leave it out until `on`. Antigravity only rests for an hour
```

## Where things are

- `crates/`: the `agent` program, in Rust. `tests/build` puts it at `bin/agent`.
- `skills/`: help for things that come back often.
- `tests/`: the tests, few and fast (`tests/parallel.py` holds them to that), and the script that makes a change live.

## Making a change live

Nothing goes live without a super critical review, by a fresh agent that did none of the work, of three things: the suggestion (before it is built), the research behind it, and the code. What it finds is mended and looked at again. Each new commit tells of them, a line for each, or `tests/ship` refuses it: `Reviewed-Suggestion: WHO, AND WHAT CAME OF IT`, `Reviewed-Research: ...`, `Reviewed-Code: ...`. This holds for this project only.

After committing, run `tests/ship` and let it run in the background. It tests the last commit, pushes it to GitHub and updates this computer.
If a test fails, nothing changes. If the new version does not work once it is live here, the old one comes back.

## License

[PolyForm Noncommercial 1.0.0](LICENSE), Copyright (c) 2026 HenrikDK2.

To measure faces, `agent compare` fetches two files by Google once, 87 MB, into `~/.cache/agent-harness/compare-models`: the network [GLR v4](https://huggingface.co/google/glr-v4) and the head [GNM v4](https://huggingface.co/google/gnm-v4). Both are under the [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0); `crates/compare/models/head.txt` names places on that head. They run on this computer, and no picture leaves it.
