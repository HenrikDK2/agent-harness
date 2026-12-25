# Rust iteration speed

Loaded only in Rust repositories (`Cargo.toml` detected). `lead` includes this page (or its concrete commands and env) in Rust `worker` and `runner` briefs; `scout` and `reviewer` skip it.

## Build cache and worktrees

- Set `CARGO_INCREMENTAL=0` in ephemeral worktrees and whenever `RUSTC_WRAPPER=sccache` is active (incremental compilation disables `sccache` for workspace crates and bloats throwaway `target/`).
- Use `mold` on Linux (or `lld` fallback) to cut link time.
- On shared VMs (≤8 vCPUs) with local worktrees: share one `CARGO_TARGET_DIR` when features and `RUSTFLAGS` match, so Cargo's target lock serializes builds and reuses proc-macros, build scripts and `clippy` artifacts that `sccache` cannot cache.
- On high-core hosts or when features/`RUSTFLAGS` diverge: keep per-worktree `target/` dirs, set `CARGO_BUILD_JOBS` to `cores/N` for `N` concurrent builds, and seed only via copy-on-write reflinks (`cp -a --reflink=always` on btrfs/XFS, `cp -Rc` on macOS)—never plain hardlinks (`cp -al` corrupts in-place writes).
- Keep `--all-features`, feature sets and `RUSTFLAGS` aligned across dev, prebuild and gate commands so Cargo does not build duplicate graphs.

## Worker inner loop

- Iterate without checks or with `cargo check -p <crate>`; run `cargo clippy --no-deps -p <crate> --tests -- -D warnings` once at the end (`clippy-driver` is uncached by `sccache`).
- Scope tests while iterating: `cargo test -p <crate> --lib` (plus affected `--test <name>` or `--tests` before `DONE`), or `cargo nextest run -p <crate>` when installed (`nextest` skips doctests; run `cargo test --doc -p <crate>` if doctests changed).
- Never build or test the whole workspace in a worker; dependents and `<project-gate>` belong to the warm `runner`.

## Manifests, build scripts and tests

- Group integration tests under `tests/<suite>/main.rs` instead of many top-level `tests/*.rs` binaries (each file links a separate binary).
- Every `build.rs` emitting `cargo::rerun-if-*` must also emit `cargo::rerun-if-changed=build.rs` and watch narrow inputs only—never the workspace `Cargo.toml` or wide asset trees.
- Keep `*-api` crates thin, drop unused deps, keep test-only deps in `[dev-dependencies]`, avoid accidental feature unification, and keep `[profile.dev.package."*"]` optimization selective on low-core VMs.
- Use `cargo metadata --locked --offline --no-deps` when only manifest or lockfile metadata is needed.
