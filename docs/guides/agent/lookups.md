# Lookups

One command per need ([more](README.md)):

- Search text: `agent find REGEX PATH...` or `agent find -e FIRST -e SECOND PATH...`. Capped multi-file results prioritize source matches ahead of lockfiles and minified assets.
- Line ranges: `agent read FILE 12-36 80-95` or `agent read FILE:12-36 OTHER:1-20`
- A file's definitions: `agent outline FILE...`
- A required full file (<=400 lines): native read tool
- Session context / guard / diagnostics: `agent harness sync`, `agent harness guard`, `agent harness doctor`, `agent harness check-paths`

## Claude Code `PreToolUse` guard

Wire `agent harness guard` on `PreToolUse` (`matcher: "Bash"`) in `~/.claude/settings.json` to block raw `cat`, `head`, `tail`, `sed -n`, `grep`, `rg`, and `git grep` and redirect them to `agent read`/`find`/`outline`. Pipelines, redirects, `sed -i`, `tail -f`, and non-lookup commands pass through untouched.
