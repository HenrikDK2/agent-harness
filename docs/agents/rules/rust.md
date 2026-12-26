# Rust

For Rust repos (`Cargo.toml`). `lead` includes this in Rust `worker`/`runner` briefs (crate rules also for Rust `reviewer`; `scout` skips).

## Worktrees and builds

- **Per-worktree `target/` only — never share `CARGO_TARGET_DIR`:** branches mix `.rlibs` (phantom `E0599`/`E0063`, invalidation). Probe CoW with a non-empty temp file (`cp --reflink=always`/`cp -Rc`) and skip copy on `ext4` (never `--reflink=auto` or `cp -al`). Reuse per-area worktrees, skip warm copy for non-build tools (`typos`, `rustfmt`, `git`), and cache release tools (`xtask`) across worktrees by input hash.
- `bin/agent run`/`check` auto-enables `sccache`, `CARGO_INCREMENTAL=0`, disk-scaled `SCCACHE_CACHE_SIZE`, and shared-host `flock` (not multi-VM cloud; `HARNESS_CARGO_LOCK=1|0`). With `sccache >=0.21`, it sets `SCCACHE_BASEDIRS=<worktree>`, `SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS`, and `--remap-path-prefix=<worktree>=/workspace` (unless `.cargo/config.toml` sets `rustflags`), dropping inherited `SCCACHE_BASEDIRS` outside the worktree.
- `bin/agent cargo-lock [--exclusive] CMD...` (and `bin/agent run`/`check`) runs `HARNESS_CARGO_SLOTS` lightweight builds (2 on `>=12` cores: `LOCK.1`/`LOCK.2` under shared `LOCK`) with `SIGTERM`/`SIGINT` forwarding; gates, benchmarks, and workspace runs take exclusive `LOCK` (`${XDG_CACHE_HOME:-$HOME/.cache}/agent-logs/cargo-build.lock`). Raw wrappers use `flock -o` (`--close`).
- `sccache` skips `bin`, `proc-macro`, `clippy-driver`, errors on `CARGO_INCREMENTAL=1`; `-Zthreads=0`/`-Zshare-generics=y` lower/reject hits. Hybrid `rustc-wrapper`s gate by crate type, expand/bypass `@` response files, and bypass `build_script_*`.
- Use `mold` on Linux (`lld` fallback). Pre-warm `sccache` on `main` per wave. Align `--all-features`, features, `RUSTFLAGS` across dev/prebuild/gate.

## Inner loop

- Iterate with `cargo check -p <crate> --lib`; finish with `cargo clippy --no-deps -p <crate> --tests -- -D warnings`.
- Test `-p <crate> --lib` + affected `--test <name>` with `cargo nextest run` when installed (process per test; pass `--config-file "$PWD/.config/nextest.toml"` from repo root with nested `--manifest-path`), else `cargo test`. Doctests: `cargo test --doc -p <crate>`.
- Pass `--keep-going` to multi-crate `clippy`/pre-review gates, `--no-fail-fast` to multi-crate `nextest` gates.
- Workers never build/test the whole workspace; warm `runner` owns dependents and `<project-gate>`.

## Thin crates, manifests, tests

- Layout: `crates/<domain>/<crate>/{Cargo.toml,src/,api/{Cargo.toml,src/},tests/}`. Require `<crate>-api` when a crate >5,000 source lines and transitive consumers >50,000 combined; cap `api/` at 5,000 lines.
- `api/` holds shared types, constants, traits, pure fns; never depends on impl or heavy deps. Consumers depend on `api` directly; impl re-exports API; verify DI/`install()` (direct on hot paths) with incremental builds.
- Consolidate integration tests into `tests/<suite>/main.rs`. Drop unused deps, keep test deps in `[dev-dependencies]`, avoid feature unification, keep `[profile.dev.package."*"]` selective on low-core VMs.
- `build.rs` with `cargo::rerun-if-*` emits `cargo::rerun-if-changed=build.rs` and watches narrow inputs only (never workspace `Cargo.toml`/wide assets).
- Packages/targets: `bin/agent crates [FILTER]` or `cargo metadata --locked --offline --no-deps`. Verify `Cargo.lock`: `cargo metadata --locked --offline >/dev/null` (**omit `--no-deps`**).
