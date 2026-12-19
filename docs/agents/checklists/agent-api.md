# Agent-First API & Signature Card Standard

Keep project SDKs zero-digging so agents ship on the first try without opening internal crates.

- **API shape:** Expose one prelude import and one unified top-level facade with named presets (e.g., `App::preset(...)`) wiring subsystems behind ~10 fluent methods; keep low-level crates as optional escape hatches.
- **Zero-footgun ergonomics:**
  - Separate one-time authoring (`set_*`/`add_*`) from zero-bloat per-tick runtime mutators (`move_*`, `advance_*`, `step_with_*`).
  - Use one human unit everywhere (e.g., meters `f32`, seconds `f32`); validate finite/positive inputs at the boundary; latch deferred authoring errors persistently (`check_ref()`) so repeated calls never silently succeed.
  - Return a flat 1:1 telemetry/report struct (no drilling into sub-rigs) and implement `From<SdkError>` into the host/runtime error type so `?` works everywhere.
  - Deduplicate internal tables/caches so repeated presets never overflow.
- **Split reference cards (`docs/reference/`, uncapped, no prose walls):**
  - One short **Overview card** (`docs/reference/<sdk>.md`, ~120–160 lines): prelude import, 10-line quickstart, core methods, Runtime Gotchas box, and a routing table to 2–4 focused **domain signature cards** (`sdk-<domain>.md`).
  - Every card includes: (a) 100% verbatim public signatures, enum variants, struct fields, and return/error types; (b) **Runtime Gotchas & Limits** (capacities, cell sizes, macro/recursion limits, read-only vs. mutable wrappers, `Cargo.toml` dep rules); (c) copy-pasteable end-to-end recipes (including host/ECS/app wiring).
- **Anti-drift verification:** Require an `api_card_sync` integration test asserting every listed symbol/token exists in the card and compiling + running every recipe and preset.
