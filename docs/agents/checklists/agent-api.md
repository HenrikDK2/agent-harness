# Agent-First API & Signature Card Standard

Keep project SDKs zero-digging so agents ship on the first try without opening internal modules.

- **API shape:** Expose one entry-point import and one unified top-level facade with named presets (e.g., `App.preset(...)`) wiring subsystems behind ~10 fluent methods; keep low-level modules as optional escape hatches.
- **Zero-footgun ergonomics:**
  - Separate one-time authoring (`set_*`/`add_*`) from zero-bloat per-tick runtime mutators (`move_*`, `advance_*`, `step_*`).
  - Use one human unit everywhere (e.g., meters, seconds); validate finite/positive inputs at the boundary; latch deferred authoring errors persistently so repeated checks never silently succeed.
  - Return a flat 1:1 telemetry/report object (no drilling into sub-rigs) and support direct error conversion into the host/runtime error type.
  - Deduplicate internal tables/caches so repeated presets never overflow.
- **Split reference cards (`docs/reference/<sdk>/`, uncapped, no prose walls):**
  - One short **Overview card** (`docs/reference/<sdk>/README.md`, ~120–160 lines): entry-point import, 10-line quickstart, core methods, Runtime Gotchas box, and a routing table to 2–4 focused **domain signature cards** (`docs/reference/<sdk>/<domain>.md`).
  - Every card includes: (a) 100% verbatim public signatures, types, fields, enums, and return/error types; (b) **Runtime Gotchas & Limits** (capacities, cell sizes, recursion/macro limits, read-only vs. mutable wrappers, dependency manifest rules); (c) copy-pasteable end-to-end recipes (including host/app wiring).
- **Anti-drift & review:** Require an `api_card_sync` integration test verifying every listed symbol exists and compiling/running every recipe and preset. Reviewers run a **Cold-Read Parity Check** (100% verbatim parity, zero fake/hardcoded telemetry, zero swallowed/transient latched errors, real `api_card_sync` assertions).

## Cold-start API trial
Optional validation of a new SDK before enforcing this style across the repo.

1. Spawn one zero-context worker given **only** the Overview and domain signature card (hard 5-minute budget).
2. Record `FIRST_EDIT` time (TTFE), files read, and whether compile/lint/tests pass first try.
3. Stop and interrogate any TTFE `>60s`, internal module read or first-try failure.
4. Fix the API and card together, ratcheting every improvement.
5. Enforce the style once TTFE `<=60s`, `0` internal reads and a first-try pass are proven.
