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
