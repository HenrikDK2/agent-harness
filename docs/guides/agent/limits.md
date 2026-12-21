# Retrieval limits

Explicit local index; no network or model required.

- Protect `${XDG_CACHE_HOME:-~/.cache}/agent-peek/index.sqlite` like source: signatures, locations, docstrings and notes. The legacy directory name preserves existing indexes and sessions. Invalidation removes manifests and orphan parses; notes persist until cache deletion.
- Git supplies tracked and nonignored untracked paths. Deleted paths disappear on refresh. Each root/scope/commit has its own manifest. Identical SHA-256, parser version and language share parsing. Worktree queries rehash the scope; stale results require refresh. Refreshing one file leaves unrelated changes stale. No transaction freezes concurrent writers. Pin commits for repeatable reads.
- `status` lists hashes and issues. Binary, oversized (>2,000,000 bytes), symlink and unsupported inputs have incomplete coverage. Long lines may support text only. Narrow the scope to bound CPU and memory. IDs depend on path, kind, qualified name and occurrence; re-resolve after moves or duplicate reordering.
- Python uses AST locations. Rust uses the [pinned parser](../../../bin/retrieval/requirements.txt) when installed. Other adapters and fallback Rust use patterns. `AST` and `syntax` describe syntax; macros and dispatch can hide links. Markdown supports ATX, Setext and fenced examples. Other adapters have [gaps](documents.md).
- Default 4,000 bytes; maximum 8,000 and 400 lines. Partial? Page or request ranges. Manifest changes reset supplied facts, misses and read reuse.

## OpenCode

`execute.before` redirects interactive searches and dumps to `bin/agent`. Keep required native reads and pinned Git review. No shell? Request a lookup.

OpenCode redirects standalone literal `cargo test` to [capture](capture.md). Only a runner with permission for the inner command can proceed. Use simple space-separated arguments. Keep unsupported commands (including toolchain, manifest and config overrides) verbatim under existing permissions. Aliases, compound tests, interpreter strings, scripts and alternate hosts are outside this guard. Shell users control their environment; role labels alone cannot enforce identity.

[Update](../../../README.md#install) migrates stock permissions. Apply reported differences to customized policies without widening access. Restart OpenCode.

The context hook removes redirected schemas and optional media, automation and session administration for subagents. Check provider support with [surface tests](../../../tests/surface.py). `AGENT_MEASURE_SCHEMAS=1` adds local context byte counts to step metrics. Wire sizes can differ.
