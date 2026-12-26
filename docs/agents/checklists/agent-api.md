# Agent-First API & Signature Card Standard

Keep project SDKs zero-digging so agents ship first try without opening internal modules.

- **API shape:** one entry-point import and one unified facade with named presets (`App.preset(...)`) wiring subsystems behind ~10 fluent methods; keep low-level modules as optional escape hatches.
- **Ergonomics:**
  - Separate one-time authoring (`set_*`/`add_*`) from zero-bloat per-tick mutators (`move_*`, `advance_*`, `step_*`).
  - Use one human unit everywhere (meters, seconds); validate finite/positive inputs at the boundary; latch deferred authoring errors persistently so repeated checks never silently succeed.
  - Return flat 1:1 telemetry/report objects and support direct error conversion into the host error type.
  - Deduplicate internal tables/caches so repeated presets never overflow.
- **Split reference cards (`docs/reference/<sdk>/`, uncapped, no prose walls):**
  - One **Overview card** (`README.md`, ~120–160 lines): entry-point import, 10-line quickstart, core methods, Runtime Gotchas, and routing table to 2–4 **domain cards** (`<domain>.md`).
  - Each card includes: verbatim public signatures/types/errors, **Runtime Gotchas & Limits**, and copy-pasteable end-to-end recipes.
- **Anti-drift & review:** require an `api_card_sync` integration test verifying every listed symbol and running every recipe/preset. Reviewers run a **Cold-Read Parity Check** (verbatim parity, no fake telemetry, no swallowed latched errors, real `api_card_sync` assertions).

## Cold-start API trial
Optional check for a new SDK before enforcing this style:
1. Run one zero-context worker given **only** the Overview and domain card (5-minute budget).
2. Record `FIRST_EDIT` time (TTFE), files read, and first-try compile/lint/test result.
3. Fix API and card together on any TTFE `>60s`, internal read, or first-try failure.
4. Enforce once TTFE `<=60s`, `0` internal reads, and first-try pass are proven.
