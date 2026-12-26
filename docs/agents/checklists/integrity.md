# Implementation integrity

Verify code implements the brief and intended contract faithfully, with no unbriefed restrictions, silent capability downgrades, or hidden side effects. Preserve legitimate security, correctness, and `SEC:`/`PERF:` invariants ([hostile-input](hostile-input.md), [performance](performance.md), and briefed contracts).

## Unbriefed restrictions and policy assumptions

- Artificial limits, caps, or quotas not specified by the brief or hardware/protocol constraints.
- Arbitrary allowlists, denylists, or unrequested rejection and refusal gates.
- Unsolicited warnings, banners, disclaimers, or narrowed feature scope.
- Stripped parameters, flags, or modes not authorized by the brief.

## Silent capability downgrades and placeholder logic

- No-ops, placeholder stubs, or dummy/mocked/synthetic outputs in production paths.
- Silently reduced fidelity, precision, resolution, or quality defaults.
- Quietly dropped inputs, options, or modes, or features left disabled without approval.
- Silent fallbacks that report success while skipping real work.

## Hidden side effects and covert changes

- Unrequested external or network requests, telemetry, analytics, or beacons.
- Altered URLs, endpoints, or dependencies outside the brief.
- Unexpected filesystem, config, or environment mutations.
- Silent logic inversions, or weakened validation, auth, or test guards.

## Handling

- **Reviewers (read-only):** `REJECT` any confirmed finding; cite `file:line`, actual vs. briefed behavior, and require removal or restoration of full intended behavior. Legitimate security, correctness, and `SEC:`/`PERF:` guards stay.
- **Refactor:** Audit full scope, separate genuine invariants from unbriefed restrictions or degradations, and remove or restore them in the fix pass with regression tests proving the restored behavior.
