# Lookups

One command per need, from the checkout root ([more](README.md)):

- Search text: `bin/agent find REGEX PATH...` or `bin/agent find -e FIRST -e SECOND PATH...`. Capped multi-file results prioritize source matches ahead of lockfiles and minified assets.
- Line ranges: `bin/agent read FILE 12-36 80-95`
- A file's definitions: `bin/agent outline FILE...`
- A name's definition and uses: `bin/agent around NAME --scope DIR`
- Rows of CSV, JSONL, SQLite: `bin/agent data FILE`
- A required full file: native read tool

## Shell guard in OpenCode

For every role with a shell, on files of the checkout and its worktrees.

**Run through `bin/agent`, in the same call:** `grep`, `egrep`, `fgrep`, `rg`, `git grep`, `find` by name, `cat`, `head`, `tail`, `nl` and `sed -n` line ranges.

- `find --as=PROG` and `read --as=PROG` take that program's arguments, so patterns, files and exit status keep their meaning. The result names what ran.
- One file piped into `head`, `tail`, `grep` or a line range becomes one call.
- Output into a pipe passes whole. Shown output is capped and says how to go on.
- Each command needs the permission it would need as written.

**Refused:** `find -exec`, `tail -f`, `find` from the root, unbounded searches and searches outside the checkout. Where a command means the same, the refusal holds all of it, with every lookup in the call answered. A `grep -r` from `.` skips folders that Git ignores and says so; name such a folder to search it.

**Left as written:** filters on another command's output, writes (heredoc, redirect, `sed -i`), files outside the checkout, pinned `git show`, `git diff` and `git grep REV`, other machines, lookups inside scripts, `awk`, `xargs`, and other piped or grouped reads. So is everything when `bin/agent` is missing or does not start.

`bin/agent branch metrics --tools` shows how many lookups the agent asked `bin/agent` for, the guard rewrote, refused or left.

## Claude Code

`install.sh` adds a `PreToolUse` [hook](../../../lib/claude-lookups.mjs) on Bash to `.claude/settings.json`. It only refuses lookups, naming the command to send; it never rewrites or approves, so it does not bear on the permission prompt (which may now ask about `bin/agent`). It needs Node 23.6+; without it or `bin/agent`, or if it fails, commands run as written. To keep it out, keep an entry naming `claude-lookups`, such as `: claude-lookups`. Its `SessionStart` hook matches `"startup|clear|compact"`, skipping redundant `resume`/`fork` syncs.
