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

## What I may run myself

```sh
agent harness doctor   # is everything set up and working?
agent usage            # how much each AI provider has left, and which one works next
```

## Where things are

- `bin/`: the `agent` command.
- `lib/`: the program behind it.
- `workflows/`: how each kind of work is done and checked. Edit a file to change it.
- `skills/`: help for things that come back often.
- `tests/`: the tests, and the script that makes a change live.

## Making a change live

After committing, run `tests/ship` and let it run in the background. It tests the last commit, pushes it to GitHub and updates this computer.
If a test fails, nothing changes.

## License

[PolyForm Noncommercial 1.0.0](LICENSE), Copyright (c) 2026 HenrikDK2.
