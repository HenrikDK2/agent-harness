# Retrieval limits

Indexing is explicit. No network, server, background watcher, model or telemetry is needed by peek.

- Cache: `${XDG_CACHE_HOME:-~/.cache}/agent-peek/index.sqlite`. Treat as source: includes signatures, docstrings, locations and user notes. Invalidation removes a manifest and orphan parses; session notes remain. Remove the cache directory when idle to clear everything.
- Git supplies tracked and nonignored untracked paths. Deleted paths disappear on refresh. Each root/scope/commit has its own manifest. Identical SHA-256, parser version and language share parsing. Worktree queries rehash the scope; stale results require refresh. Refreshing one file leaves unrelated changes stale. No transaction freezes concurrent writers. Pin commits for repeatable reads.
- `status` lists hashes and issues. Binary, oversized (>2,000,000 bytes), symlink and unsupported inputs have incomplete coverage. Long lines may support text only. Narrow the scope to bound CPU and memory. IDs depend on path, kind, qualified name and occurrence; re-resolve after moves or duplicate reordering.
- Python uses AST locations. Other code adapters use patterns; braces, comments, macros and dispatch can mislead them. `AST` marks syntax, never a resolved runtime target. Markdown supports ATX, Setext and fenced examples. Other document adapters have [gaps](documents.md).
- Advanced output defaults to 4,000 bytes, maximum 8,000 and 400 lines. If truncated, reduce the page size or request a range. Session facts are caller-supplied. Changed manifests reset facts, misses and read reuse.

## OpenCode

`execute.before` steers shell command positions (including chains, substitutions and pipes) and native `grep`/`glob` to peek. Required native reads, Git review, scripts and tests remain available. No shell for a role? Ask the lead for a lookup.

This is guidance, not a sandbox. Aliases, nested interpreter strings, scripts, external terminals, alternate tool names, and hosts without this hook are outside coverage. Existing harness sync settings are independent.
