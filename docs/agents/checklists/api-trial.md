# Cold-start API trial

Optional validation for new project SDKs before enforcing an [agent-api](agent-api.md) style across the repo.

1. Spawn one zero-context worker given **only** the Overview + domain signature card (hard 5-minute budget).
2. Record `FIRST_EDIT` timestamp (TTFE), files read, and whether compile/lint/tests pass on the first try.
3. Stop and interrogate on any `>60s` TTFE, `>0` internal module reads, or first-try failure.
4. Fix the API and signature card together, monotonically ratcheting every improvement.
5. Enforce the SDK style once `<=60s` TTFE, `0` internal reads, and first-try pass are proven.
