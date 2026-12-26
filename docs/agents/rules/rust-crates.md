# Thin Crates and Code Quality

For Rust repositories (`Cargo.toml`). Design for fast incremental builds, minimal dependency fan-out and readable code; include in Rust `worker`/`reviewer` briefs alongside [rust.md](rust.md).

## Structure

```text
crates/<domain>/<crate>/
├── Cargo.toml
├── src/
├── api/
│   ├── Cargo.toml
│   └── src/
└── tests/
```

## Thin crate rules

- Require `<crate>-api` when a crate exceeds 5,000 source lines and its transitive downstream consumers exceed 50,000 source lines combined.
- Limit API crates to 5,000 source lines.
- Keep shared types, constants, traits and lightweight pure functions in `api/`.
- API crates must never depend on their implementation or heavy dependencies.
- Consumers depend directly on API crates. Implementations re-export their APIs for compatibility.
- Connect implementations through dependency injection or explicit `install()` registration. Preserve direct calls in performance-critical paths.
- Avoid unnecessary abstractions and redundant dependencies.
- Move tests with their owning code. Consolidate compatible integration tests into one binary per crate.

## Code quality checks

- Separate logical steps with blank lines. Avoid more than 12 consecutive statements without separation.
- Reject vague module names such as `utils`, `helpers`, `misc` and `common` outside tests.
- Reject duplicated production code spanning 10 or more lines.
- Replace complex tuples and tuple destructuring with named types.
- Limit functions to six arguments, including tuple-packed arguments.
- Avoid repeated variable shadowing that unnecessarily breaks expression chains.
- Reuse existing functionality and maintain one canonical implementation.

## Enforcement

Automate these rules in CI. Apply readability checks to newly written code, excluding unchanged moves and generated code. Track existing architectural debt against the base revision. Reject new violations, growing debt and unapproved exceptions. Preserve behavior, performance, compatibility and test coverage. Verify improvements with representative incremental-build measurements.
