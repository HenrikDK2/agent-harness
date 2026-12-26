# Cloud sub-agents

For `lead` in a cloud session. Cloud VMs start cold and re-read rules: they buy parallel CPU/RAM/disk, not tokens.

| Work | Runs in |
| --- | --- |
| `worker` batches; slow `runner` builds/suites/benchmarks | Own VM |
| `scout`, `reviewer`, small checks/fixes | Local sub-agent (`scout`/`reviewer`/`runner` if defined) |

- **Spawn (Claude):** `create_session` (`claude-code-remote`) with `source_url`, `source_revision`, a new `claude/<topic>` `outcome_branch`, and the [band's](token-quality.md#1-bands) `model`/`effort`. Other hosts use their cloud spawn tool. If unavailable or failed, use an ordinary sub-agent; never retry.
- **Before:** VMs see pushed commits only. Push an unpushed base as `claude/<topic>`, never ungated `main`.
- **Brief:** after the band line, write `role: <role>, not lead; spawn no sessions, and no agents except a worker's research scout`. Include base SHA, `outcome_branch`, rule files (`worker` also reads [cloud-worker](cloud-worker.md); runners never push), and your session ID (`get_session`) for `send_message` (`DONE <sha> <branch>` or `BLOCKED <reason>`).
- **After:** end your turn; never poll. Message a running worker only to stop, reject (`priority: now`), or rescope (no acknowledgements). List children with `list_sessions` (`children: true`). Fetch and verify SHA before review/merge; send fixes to the same session. If GitHub blocks deleting a landed branch, list it for the user.
