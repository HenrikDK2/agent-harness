# Rust iteration speed

Loaded only in Rust repositories (`Cargo.toml` detected). `lead` includes this page (or its commands) in Rust `worker` and `runner` briefs; `scout` and `reviewer` skip it.

## Worktrees and builds

- **Per-worktree `target/` only — never share one `CARGO_TARGET_DIR` across worktrees:** Cargo stores workspace-relative dep paths with mtime fingerprints and identical hashes across branches, causing worktrees to link each other's `.rlibs` (phantom `E0599`/`E0063` errors and constant invalidation). Seed a fresh `target/` only via copy-on-write reflinks (`cp -a --reflink=always` / `cp -Rc`), never hardlinks (`cp -al`).
- `bin/agent run`/`check` auto-enables `sccache` (when installed), `CARGO_INCREMENTAL=0`, disk-scaled `SCCACHE_CACHE_SIZE`, and shared-host `flock` serialization (skipped on multi-VM cloud; override `HARNESS_CARGO_LOCK=1|0`). For raw `cargo` wrappers on a shared host, lock `"${XDG_CACHE_HOME:-$HOME/.cache}/agent-logs/cargo-build.lock"`.
- Use `mold` on Linux (`lld` fallback). Pre-warm `sccache` on `main` after landing each wave. Keep `--all-features`, features and `RUSTFLAGS` aligned across dev, prebuild and gate.

## Worker inner loop

- Iterate with `cargo check -p <crate> --lib`; run `cargo clippy --no-deps -p <crate> --tests -- -D warnings` once at the end (`clippy-driver` is uncached by `sccache`).
- Scope tests to avoid linking unused binaries: `cargo test -p <crate> --lib` plus affected `--test <name>`, or `cargo nextest run -p <crate>` (run `cargo test --doc -p <crate>` if doctests changed).
- Never build or test the whole workspace in a worker; dependents and `<project-gate>` belong to the warm `runner`.

## Manifests, build scripts and tests

- Group integration tests under `tests/<suite>/main.rs` instead of many top-level `tests/*.rs` binaries.
- Every `build.rs` emitting `cargo::rerun-if-*` must also emit `cargo::rerun-if-changed=build.rs` and watch narrow inputs only—never workspace `Cargo.toml` or wide asset trees.
- Keep `*-api` crates thin, drop unused deps, keep test-only deps in `[dev-dependencies]`, avoid accidental feature unification, and keep `[profile.dev.package."*"]` optimization selective on low-core VMs.
- Use `cargo metadata --locked --offline --no-deps` when only manifest or lockfile metadata is needed.
