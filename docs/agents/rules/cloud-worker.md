# Cloud worker

For VM workers.

- After each item: commit, push the briefed branch only, then `ReadNotifications`; obey a stop or reject first.
- Before `DONE` or WIP handoff: run `<check-changed-cmd>` (if bound); end the handoff commit (empty if pushed) with trailer `Docs: <paths|none>`, then push.
- Never `sleep` on a build: run it in the background and end your turn.
- `send_message` the `lead` only `CHECKPOINT`, `DONE <sha> <branch>`, `BLOCKED <reason>` or a blocking question: ≤80 words, no acknowledgements.
- No `bin/agent branch`: the `lead` keeps the records.
