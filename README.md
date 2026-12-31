# agent-harness

My own setup for coding agents. It gives them a few short rules, and it lets them work on a project by themselves while keeping the main copy safe.
It is made for me, not for general use.

## How to use it

Once in each project, run this in the project's folder:

```sh
agent task init
```

Then tell any agent:

> Run `agent task` and do what it prints. I want ...

In T3 Code, the first `agent task` adds a second Claude entry to T3's settings, "Claude worker", which gives workers fewer tools and so starts them with fewer tokens. It is added once: switch it off or delete it there, and it stays that way.

## In a cloud session

1. Set the machine up with `curl -fsSL https://raw.githubusercontent.com/HenrikDK2/agent-harness/main/cloud-setup.sh | sh`
2. Once, run `agent task init` in the project and commit `.agent.toml`: a cloud clone has only what is committed.
3. Tell the agent: "Run `agent task` and do what it prints. I want ..."

On such a machine nothing caps the workers: not `workers`, its memory or its load. Commands run without a question each, except in plan mode and where your own rules ask.

In a Claude cloud session each worker gets a machine of its own. A task goes there and back over branches `claude/agent-task-...` on origin, which are deleted once it is done. Its words, your settings and its pictures are encrypted there; the code and commit messages are as public as the project. In the clouds of Codex and Google, workers share the lead's machine.

Where the app runs hooks, a helper that is not sent to `agent task` is refused. Where it runs none, only the words of the rules hold the agent to it.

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
agent usage off Google # an app does not work, or is not to be used: leave it out until `on`
```

## Where things are

- `crates/`: the `agent` program, in Rust. `tests/build` puts it at `bin/agent`.
- `workflows/`: how each kind of work is done and checked. Edit a file to change it.
- `skills/`: help for things that come back often.
- `tests/`: the tests, and the script that makes a change live.

## Making a change live

After committing, run `tests/ship` and let it run in the background. It tests the last commit, pushes it to GitHub and updates this computer.
If a test fails, nothing changes. If the new version does not work once it is live here, the old one comes back.

## License

[PolyForm Noncommercial 1.0.0](LICENSE), Copyright (c) 2026 HenrikDK2.

To measure faces, `agent compare` fetches two files by Google once, 87 MB, into `~/.cache/agent-harness/compare-models`: the network [GLR v4](https://huggingface.co/google/glr-v4) and the head [GNM v4](https://huggingface.co/google/gnm-v4). Both are under the [Apache License 2.0](https://www.apache.org/licenses/LICENSE-2.0); `crates/compare/models/head.txt` names places on that head. They run on this computer, and no picture leaves it.
