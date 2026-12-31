---
name: wrap-up
description: Open this file before you act on /wrap-up, "wrap up", "make it production ready" or "I want to delete the folder and clone it again". Fixes what is known to be broken, saves all unfinished work to origin, cleans this computer up and proves that a fresh clone has it all.
---

# Wrap up

Only when the user asks. You lead, workers change code. `agent task wrap-up` pushes, proves and removes: never push, force, rewrite history, remove anything or delete the folder yourself. Its steps say what comes next and why they refuse; do that. Long ones run in the background.

1. `agent task` (sets up a project with no list), then `agent task wrap-up "THEIR WORDS"`. No new work. Unsure whose origin is: ask the user once; not theirs: say so and stop.
2. Every known fault (finding, failing test, build warning that counts) is a task (`--as fix`). What cannot be fixed, name it: then the build is NOT ready, whatever later steps say. All tests and the optimized release build pass.
3. Done work lands. Half a feature in main that shows or breaks something is taken out by a task and kept with its unfinished work. Each unfinished task: `agent task brief` with what is missing and how to go on.
4. `agent task wrap-up save [PATH|BRANCH|COMMIT...] [--from "WHERE"]`. PATH: what a clone lacks and nobody can make again (evidence, ignored files, what we made outside the project). BRANCH or COMMIT: one only git's log or an app's refs hold. --from: where the rest is fetched from. In doubt save it, and say so. A secret or refused file in commits, or a change that may be the user's own (half merge, hidden edit): ask first.
5. `agent task wrap-up clean`. Ignored files nothing can make again go to `save PATH`. Show the user its list once, with what would be lost, and pass their answer on with `--yes`. An upload they allow: save again.
6. `agent task wrap-up proof`. Fix what it names. Report shortly: ready or not, what was fixed, what is unfinished and where, what was removed or is not saved.
