# Cloud sub-agents

Cloud VMs start cold, trading rule reloads for parallel CPU, RAM and disk.

| Work | Runs in |
| --- | --- |
| `worker` batches; slow `runner` builds/suites/benchmarks | Own VM |
| `scout`, small checks/fixes | Local sub-agent |
| `reviewer` | Local if the [review route](token-quality.md#2-reviewer-routing) permits |

- **Spawn (Claude):** `create_session` (`claude-code-remote`) with `source_url`, `source_revision`, new `claude/<topic>` `outcome_branch` and work-band `model`/`effort`. Use the host's cloud spawn tool. On failure or unavailability, use an ordinary sub-agent without retrying.
- **Before:** VMs see pushed commits only. Push an unpushed base as `claude/<topic>`, never ungated `main`.
- **Brief:** after the band line, write `role: <role>, not lead; spawn no sessions, and no agents except a worker's research scout`. Include base SHA, `outcome_branch`, rule files (`worker` also reads [cloud-worker](cloud-worker.md); runners never push), and your session ID (`get_session`) for `send_message` (`DONE <sha> <branch>` or `BLOCKED <reason>`).
- **After:** end your turn without polling. Message workers only to stop, reject (`priority: now`), or rescope. List children with `list_sessions` (`children: true`). Fetch and verify SHAs before integration; send fixes to the same worker. Report landed branches GitHub won't let you delete.
