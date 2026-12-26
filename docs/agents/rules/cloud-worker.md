# Cloud worker

For a `worker` in its own VM.

- After each item: commit, push the briefed branch only, then `ReadNotifications`; obey a stop or reject first.
- Before `DONE` or a WIP handoff: run `<check-changed-cmd>` (if bound) and include doc/no-doc commit trailers.
- Never `sleep` on a build: run it in the background and end your turn.
- `send_message` the `lead` only `CHECKPOINT`, `DONE <sha> <branch>`, `BLOCKED <reason>` or a blocking question: ≤80 words, no acknowledgements.
- No `bin/agent branch`: the `lead` keeps the records.
