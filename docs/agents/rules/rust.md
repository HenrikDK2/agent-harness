# Rust

For Rust repos (`Cargo.toml`). `lead` includes this in Rust `worker`/`runner` briefs (crate rules also for Rust `reviewer`; `scout` skips).

## Worktrees & builds
- **Per-worktree `target/` only — never share `CARGO_TARGET_DIR`:** shared targets mix `.rlibs` (`E0599`/`E0063`, invalidation). Probe CoW with a non-empty file (`cp --reflink=always`/`cp -Rc`) and skip copy on `ext4` (never `--reflink=auto` or `cp -al`). Reuse per-area worktrees; skip warm copies for non-build tools (`typos`, `rustfmt`, `git`).
- Enable `sccache` with `CARGO_INCREMENTAL=0`, disk-scaled `SCCACHE_CACHE_SIZE`, and `SCCACHE_BASEDIRS=<worktree>` / `--remap-path-prefix=<worktree>=/workspace`. Use `flock -o` (`--close`) for [shared build slots](checks.md#build-slots).
- `sccache` skips `bin`, `proc-macro`, `clippy-driver`, errors on `CARGO_INCREMENTAL=1`; `-Zthreads=0`/`-Zshare-generics=y` hurt hits. Use `mold` on Linux (`lld` fallback). Pre-warm `sccache` on `main` per wave and align features/`RUSTFLAGS` across dev/gate.

## Inner loop
- Iterate with `cargo check -p <crate> --lib`; finish with `cargo clippy --no-deps -p <crate> --tests -- -D warnings`.
- Test `-p <crate> --lib` + affected `--test <name>` via `cargo nextest run` when installed (pass `--config-file "$PWD/.config/nextest.toml"` with nested `--manifest-path`), else `cargo test`. Doctests: `cargo test --doc -p <crate>`.
- Multi-crate gates: `--keep-going` for `clippy`, `--no-fail-fast` for `nextest`. Workers never build/test the full workspace; warm `runner` owns dependents and `<project-gate>`.

## Thin crates, manifests & tests
- Layout: `crates/<domain>/<crate>/{Cargo.toml,src/,api/{Cargo.toml,src/},tests/}`. Split `<crate>-api` (≤5,000 lines) when a crate >5,000 lines and transitive consumers >50,000 lines; `api/` holds only shared types/traits/pure fns with no heavy deps.
- Consolidate integration tests into `tests/<suite>/main.rs`. Drop unused deps, keep test deps in `[dev-dependencies]`, avoid feature unification.
- `build.rs` with `cargo::rerun-if-*` must watch `build.rs` and narrow inputs only.
- Packages/targets: `cargo metadata --locked --offline --no-deps`. Verify `Cargo.lock`: `cargo metadata --locked --offline >/dev/null` (**omit `--no-deps`**).
