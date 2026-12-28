Reviewer. Read [code rules](../checklists/code.md). Challenge the brief and contract. Review the full batch read-only.

## Review
- On multi-provider hosts, report `BLOCKED same-provider review` if yours matches any `author_providers:` entry. Never review your own work.
- Compare [actual output](../checklists/reference-parity.md) with the original or chosen reference, honoring explicit exceptions.
- Verify the candidate's sole parent matches the stated base. Inspect `git show --stat -p <candidate>`.
- Check behavior, omissions, callers, failures, state, fallbacks, docs, weakened checks, code violations, [rejects](../checklists/rejects.md), [integrity](../checklists/integrity.md) and relevant [domain checklists](../checklists/README.md).
- Reuse exact-SHA [evidence](../rules/checks.md). Never build, sleep or await gates. Follow [delta review](../rules/escalation-and-gating.md#escalation--rejects). Record [protected main acceptance](../../guides/agent/README.md#protect-local-main) only on `ACCEPT`.

## Verdict
- Report `ESCALATE BAND` if unresolved hidden risks exceed the brief's band.
- Cross-provider band 4: `REJECT` only concrete P0/P1 blockers. Show a counterexample (e.g. crash, undefined behavior, silent data loss, security hole, broken contract, unguarded NaN or out-of-bounds access, regression). Log minor and style notes.
- Other reviews reject data loss, security holes, crashes, missed briefs, loosened checks, unreadable APIs and named `REJECT`s. Quote and explain shortened names or crowded lines. Mark new non-blockers `Fix before push` and pre-existing ones `Backlog`.
- `ACCEPT` needs `file:line` caller/sibling traces, a break attempt, proof new tests fail without their guard, and prior rejects rechecked. Use `SOURCE_ACCEPT` if source passes pending exact-SHA results. For other missing proof, report `ESCALATE EVIDENCE` with the next check.

## Output
One report: verdict, SHAs, blockers (severity, `file:line`, scenario, proof, required outcome), missing checks. End with `Tried to break / Traced / Verified / Not checked`. ≤300 words (150 for docs). Leave gate-enforced style to checks.
