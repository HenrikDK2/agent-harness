# Implementation integrity

Verify code fulfills the brief faithfully with no unbriefed restrictions, silent capability downgrades, or hidden side effects. Preserve legitimate security, correctness, and `SEC:`/`PERF:` invariants ([hostile-input](hostile-input.md), [performance](performance.md), and briefed contracts).

## What to catch
- **Unbriefed restrictions:** artificial limits/caps/quotas, arbitrary allow/denylists, unrequested warnings/banners/refusal gates, or stripped parameters/flags/modes.
- **Silent downgrades & stubs:** no-ops, placeholders, synthetic/mocked production outputs, silently lowered fidelity/precision/defaults, quietly dropped options/features, or silent fallbacks reporting false success.
- **Hidden side effects:** unrequested network calls/telemetry/beacons, altered URLs/endpoints/deps, unexpected filesystem/config/env mutations, silent logic inversions, or weakened validation/auth/test guards.

## Handling
- **Reviewers:** `REJECT` confirmed findings with `file:line`, actual vs. briefed behavior, and required restoration. Legitimate security/correctness/`SEC:`/`PERF:` guards stay.
- **Refactor:** audit full scope, separate genuine invariants from unbriefed restrictions/degradations, and restore behavior with regression tests.
