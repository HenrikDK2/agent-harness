# Shared shell rules

- Tool use: read instructions and files ≤400 lines fully via native reads; if unavailable, `BLOCKED <path>`. Outlines/failures aren't reads. Skip unchanged rereads and files already in this prompt.
- Preserve `<verify-cmd>` verbatim inside capture. Record evidence lost to host caps.
- Each call shows ≤8,000 bytes: send independent reads as separate calls in one turn, not joined with `;`.
