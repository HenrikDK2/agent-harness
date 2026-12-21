# Shared shell rules

- [Tool use](shared.md#tool-use): read instructions and files ≤400 lines fully via native reads; if unavailable, `BLOCKED <path>`. Outlines/failures aren't reads. Skip unchanged rereads and files already in this prompt.
- Preserve `<verify-cmd>` verbatim inside capture. Record evidence lost to host caps.
