# Retrieval limits

Local index; no network or model.

- Protect `${XDG_CACHE_HOME:-~/.cache}/agent-peek/index.sqlite` like source: signatures, locations, docstrings, extracted text and notes. Invalidation removes manifests and orphan parses. `purge --session NAME` removes indexed reading history for this scope only.
- Git supplies tracked and nonignored untracked paths. Worktree scans skip the agent index and log directories. Deleted paths disappear on refresh. Each root/scope/commit has its own manifest. Identical SHA-256, parser version and language share parsing. Queries build a missing index and refresh changed files. `status` and pinned hashes only report. Pin commits for repeatable reads.
- `status` lists hashes and issues. Binary, oversized (>2,000,000 bytes), symlink and unsupported inputs have incomplete coverage. Long lines may support text only. Narrow the scope to bound CPU and memory. IDs depend on path, kind, qualified name and occurrence; re-resolve after moves or duplicate reordering.
- Python uses AST locations. Rust uses the [pinned parser](../../../lib/requirements.txt) when installed. Other adapters and fallback Rust use patterns. `AST` and `syntax` describe syntax; macros and dispatch can hide links. Markdown supports ATX, Setext and fenced examples. Other adapters have [gaps](parity/documents.md).
- Default 4,000 bytes. Maximum 8,000 bytes and 400 lines (host edit diffs: 20,000 bytes). Page or request ranges. Manifest changes reset facts, misses and corpus-wide reuse. File reads stay reusable while their hashes match.

## OpenCode

`execute.before` runs [lookups](lookups.md) through `bin/agent` or refuses them. Writes need edit permission. Not a security boundary. No shell? Request a lookup.

Cargo and [committed](../../agents/rules/checks.md#project-bindings) checks of workers and runners go through [capture](capture.md#checks-while-editing), given permission for the inner command. Other roles' Cargo checks are refused. Unsupported forms (toolchain, manifest, config overrides) run verbatim under existing permissions. Aliases, scripts and other hosts escape this guard. Trust the checkout, runner and cache owner: hashes detect changes, not forged producers.

Cut results name odd hidden lines or failures. Edits that break syntax add `new syntax error: PATH:LINE`.

[Update](../../../README.md#update) migrates stock permissions. Apply reported differences to custom policies without widening access, then restart OpenCode.

On supported hosts, optional schemas stay in host order. `bin/agent tools search models` lists candidates; `bin/agent tools load opencode_models` selects one callable tool per session and role after permission checks.

Native reads still execute. Identical visible rereads share a receipt; slightly changed rereads emit a compact unified diff against the latest visible read (capped streak). Overlapping open-ended reads may cite exact numbered lines in the latest visible read, with their own recovery ID.
