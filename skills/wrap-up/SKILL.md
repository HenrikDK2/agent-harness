---
name: wrap-up
description: Open this file before you act on /wrap-up, "wrap up", "make it production ready" or "I want to delete the folder and clone it again". Fixes what is known to be broken, saves all unfinished work to origin, cleans this computer up and proves that a fresh clone has it all.
---

# Wrap up

Only when the user asks. In the end the build works, origin holds everything, nothing half done is left here, and the user can delete the project folder. You never delete it.

You lead. Workers make the changes, `agent task wrap-up` does all that must be exact: it pushes (you never do, and nothing is forced), proves and removes. On a large project save, clean and proof take many minutes: run them in the background. Interrupted? `agent task wrap-up` says where it stands, and each step can run again.

## 1. Begin

`agent task` (it sets up a project that has no list), then `agent task wrap-up "THEIR WORDS"`. No new work from here: running workers finish or save. Whose origin is, it may have to ask: ask the user once. Not theirs: nothing is pushed, say so and stop.

## 2. Fix what is known

Every open fix, finding, failing test and build warning that counts as one is a task (`--as fix`), done the normal way. What cannot be fixed you name plainly, and the build is then NOT ready, whatever a later step says. Then all tests and the project's optimized release build: both pass.

## 3. Unfinished

Done work lands. Half a feature already in main that shows or breaks something is taken out by a task and goes with its unfinished work; tests stay green. For each unfinished task, `agent task brief` says what is missing and how to go on: it goes with the branch.

## 4. Save

`agent task wrap-up save [PATH|BRANCH|COMMIT...] [--from "WHERE"]`. Every branch, tag and stash goes up as it is, with its history; what is not committed is a commit on top. Where others can read origin, only main goes up until the user says yes to the one upload line of `clean`; save again then. PATH: what a clone lacks and nobody can make again, such as evidence, ignored files, and what we made outside the project. BRANCH or COMMIT: also one that only git's log or an app's refs still hold. --from: where the rest is fetched from. Unsure whether it is needed? Save it, and say so. A branch whose new commits hold a secret or a file the host refuses stays here, and the line names commit and file: never rewrite it, ask. What it cannot save safely it refuses, one line each, and pushes nothing: settle each as the line says. A change that may be the user's own (a half merge, a hidden edit) you ask about first.

## 5. Clean

`agent task wrap-up clean` removes what the harness made and origin has, and prints one list of all else, also each commit that would be lost with what it removes. First judge it: ignored files that nothing can make again go to `save PATH`. Then show the user the list once, with what would be lost, and pass on their answer with `--yes`, with names or `--group GROUP` for only a part. Never remove anything by hand.

## 6. Prove

`agent task wrap-up proof` clones into an empty folder, takes the list over and runs the check. Not ready? Fix what it names, and go on from there. Report shortly, from what it says: ready or not, what was fixed, what is unfinished and where, what was removed and what is not saved. Ready: the user can delete the folder.
