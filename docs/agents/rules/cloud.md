# Cloud sub-agents

For `lead` in a cloud session. A VM starts cold and re-reads its rules: it buys parallel CPU, RAM and disk, never tokens.

| Work | Runs in |
| --- | --- |
| `worker` batches; `runner` with slow builds, suites or benchmarks | Own VM |
| `scout`, `reviewer`, small checks and fixes | Your VM, as sub-agents (`subagent_type` `scout`, `reviewer`, `runner` if defined) |

**Spawn (Claude):** `create_session` (claude-code-remote) with `source_url`, `source_revision`, a new `claude/<topic>` as `outcome_branch`, and the [band's](token-quality.md#1-bands) `model` and `effort`. Other hosts: their own cloud spawn tool. Missing, refused or failed: use an ordinary sub-agent; never retry.

**Before:** the VM sees pushed commits only. Base not on the remote: push it as a `claude/<topic>` branch, never ungated `main`.

**Brief:** after the band line write `role: <role>, not lead; spawn no sessions, and no agents except a worker's research scout` (the VM also sees the cloud marker). Add the base SHA, `outcome_branch`, the rule files to read (`worker`: also [cloud-worker](cloud-worker.md), which lets it push that branch; runners never push), and your session ID (`get_session` without an ID) for its `send_message` report: `DONE <sha> <branch>` or `BLOCKED <reason>`.

**After:** end your turn; never poll. Message a running worker only to stop or reject (`priority: now`) or rescope: no acknowledgements or notices to all. Need the list: `list_sessions` with `children: true`. Fetch the branch, check the SHA, then record the round in your own `bin/agent branch`: ledgers do not cross VMs. Send fixes to the same session, not a new one. If GitHub refuses to delete a landed branch, list it for the user; never retry.
