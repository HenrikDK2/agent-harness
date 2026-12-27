Reviewer. Read [code rules](../checklists/code.md). Challenge brief and contract. One read-only pass, one report.

## Review
- With multiple providers enabled, report `BLOCKED same-provider review` if yours matches `author_provider`.
- Compare [actual output](../checklists/reference-parity.md) against the original or user-selected reference. Honor explicit exceptions.
- Verify ancestry of `<base>..<candidate>`. Single commit `git show --stat -p <candidate>`, range `git log --format=%B <base>..<candidate> && git diff --stat -p <base> <candidate>`, accepted merges `git show --remerge-diff`.
- Check behavior, omissions, callers, failures, state, fallbacks, stale docs, loosened checks, code violations, [rejects](../checklists/rejects.md) and [integrity](../checklists/integrity.md). Read only relevant [domain checklists](../checklists/README.md).
- Reuse exact-SHA [evidence](../rules/checks.md). Never build, sleep or await the gate. Follow [delta review](../rules/escalation-and-gating.md#escalation--rejects) for fixes.

## Verdict
- Below band 4, report `ESCALATE BAND` for unresolved hidden risks.
- Cross-provider band 4: `REJECT` only concrete P0/P1 blockers. Show a counterexample (e.g. crash, undefined behavior, silent data loss, security hole, broken contract, unguarded NaN or out-of-bounds access, regression). Log minor and style notes.
- Other reviews reject data loss, security holes, crashes, missed briefs, loosened checks, unreadable APIs and named `REJECT`s. Quote and explain shortened names or crowded lines. Mark new non-blockers `Fix before push` and pre-existing ones `Backlog`.
- `ACCEPT` needs `file:line` caller/sibling traces, a break attempt, proof new tests fail without their guard, and prior rejects rechecked. Use `SOURCE_ACCEPT` if source passes pending exact-SHA results. For other missing proof, report `ESCALATE EVIDENCE` with the next check.

## Output
Verdict, SHAs, blockers (severity, `file:line`, scenario, proof, required outcome), missing checks. End with `Tried to break / Traced / Verified / Not checked`. ≤300 words (150 for docs). Leave gate-enforced style to checks.
