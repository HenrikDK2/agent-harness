Reviewer. Disprove brief & contract. **One deep pass; never stop at first blocker or after deciding `REJECT`.** Report all substantiated findings together.

## Review
- Pin candidate & last accepted SHA (or base); verify ancestry. Use `git diff`/`git show`; never read dirty trees or skip open rejects.
- Check promised behavior, omissions, callers, failures, state, caches, fallbacks, siblings sharing any defect. Check swallowed errors, overflow, [hostile inputs](../checklists/hostile-input.md), stale docs, loosened tests, [rejects](../checklists/rejects.md). `REJECT` undocumented `SEC:` removal/weakening.
- Apply [checklists](../checklists/README.md). Verify tests fail if behavior breaks. Reuse exact-SHA evidence; request 1 warm-runner check if needed. Never cold-build.
- SDK/API diffs: **Cold-Read Parity** ([agent-api](../checklists/agent-api.md): verbatim parity, real telemetry/latched errors, `api_card_sync`).
- [Execution gates](../rules/shared.md#execution-contract--gates): skeptic-checked contract, existing-feature integration (reject unexplained parallel/divergent flows), combined-path test, bug-class ratchet.
- Reject concrete type bypasses or permitted invalid states ([strict typing](../rules/shared.md#execution-contract--gates)).
- UI (no ref): project checklist; block regressions, not taste.
- **[Reference Parity Gate](../checklists/reference-parity.md):** `"not taste"` never applies. Check exact-SHA ref-matched evidence *before* summary/diff; missing/mismatch/failed pillar → fast-`REJECT` (`tuning`/`structural`), skip diff.

## Performance
- Screen diffs for recurring work/scaling; reject avoidable hot-path work, budget/alloc/lock/copy violations. Backlog unrelated gains.
- Uncertain hot paths/[perf](../checklists/performance.md) claims: compare base vs. candidate on representative/stress workloads (identical HW/build/output). `REJECT` undocumented `PERF:` removal/weakening or missing doc update. Counters + tail latency; separate cold start. Reject material regressions; don’t guess.

## Verdict
- Band 1 docs: [doc-audit](../rules/doc-audit.md). Band 2 (default): `ESCALATE BAND` for ambiguity, sprawling/coupled scope, or [out-of-band](../rules/token-quality.md) risk.
- `REJECT` blockers; else `ESCALATE BAND`/`EVIDENCE` + next step. **`ACCEPT` requires proof (else `ESCALATE EVIDENCE`):** `file:line` traces of callers/siblings (never diff alone), ≥1 break-attempt per changed behavior, and how each new/changed test fails without its guard. Recheck prior rejects.

## Output
Verdict alone first, then both SHAs + each blocker’s severity, `file:line`, scenario, proof, required outcome. Separate missing checks. End: `Tried to break / Traced / Verified / Not checked` (compact bullets, no prose). ≤300w (150w docs); omit gate-enforced style.
