# Rust

For Rust repos (`Cargo.toml`). `lead` includes this in Rust `worker`/`runner` briefs (crate rules also for Rust `reviewer`; `scout` skips).

## Worktrees and builds

- **Per-worktree `target/` only — never share `CARGO_TARGET_DIR`:** branches mix `.rlibs` (phantom `E0599`/`E0063`, invalidation). Seed fresh `target/` only via CoW reflinks (`cp -a --reflink=always`/`cp -Rc`), never hardlinks (`cp -al`); on ext4, reuse per-area worktrees or run non-build tools (`typos`, `rustfmt`, `git`) without warm copy.
- `bin/agent run`/`check` auto-enables `sccache`, `CARGO_INCREMENTAL=0`, disk-scaled `SCCACHE_CACHE_SIZE`, shared-host `flock` (not multi-VM cloud; `HARNESS_CARGO_LOCK=1|0`). Raw wrappers lock `"${XDG_CACHE_HOME:-$HOME/.cache}/agent-logs/cargo-build.lock"` with `flock -o` (`--close`) so children cannot inherit fd and deadlock.
- With `sccache` on >=12-core hosts, raw wrappers may run 2 lightweight builds: `flock -o -s LOCK flock -o LOCK.1 cargo …` (slot 2: `LOCK.2`); workspace gates/benchmarks stay exclusive (`flock -o LOCK`).
- `sccache` skips `bin`, `proc-macro`, `clippy-driver`, errors on `CARGO_INCREMENTAL=1`; `-Zthreads=0`/`-Zshare-generics=y` lower/reject hits. Hybrid `rustc-wrapper`s gate by crate type, expand/bypass `@` response files, and bypass `build_script_*`.
- Use `mold` on Linux (`lld` fallback). Pre-warm `sccache` on `main` per wave. Align `--all-features`, features, `RUSTFLAGS` across dev/prebuild/gate.

## Inner loop

- Iterate with `cargo check -p <crate> --lib`; finish with `cargo clippy --no-deps -p <crate> --tests -- -D warnings`.
- Test `-p <crate> --lib` + affected `--test <name>`: default to `cargo nextest run` when installed (process per test: avoids allocator/state flakes and `--test-threads=1`; exposes order coupling), else `cargo test`. Doctests: `cargo test --doc -p <crate>`.
- Pass `--keep-going` to multi-crate `clippy`/pre-review gates, `--no-fail-fast` to multi-crate `nextest` gates.
- Workers never build/test the whole workspace; warm `runner` owns dependents and `<project-gate>`.

## Thin crates, manifests, tests

- Layout: `crates/<domain>/<crate>/{Cargo.toml,src/,api/{Cargo.toml,src/},tests/}`. Require `<crate>-api` when a crate >5,000 source lines and transitive consumers >50,000 combined; cap `api/` at 5,000 lines.
- `api/` holds shared types, constants, traits, pure fns; never depends on impl or heavy deps. Consumers depend on `api` directly; impl re-exports API. Wire via DI or `install()` (keep direct calls on hot paths); verify with incremental-build measurements.
- Consolidate compatible integration tests into one binary per crate (`tests/<suite>/main.rs`). Drop unused deps, keep test deps in `[dev-dependencies]`, avoid feature unification, keep `[profile.dev.package."*"]` selective on low-core VMs.
- `build.rs` with `cargo::rerun-if-*` must also emit `cargo::rerun-if-changed=build.rs` and watch narrow inputs only (never workspace `Cargo.toml`/wide assets).
- Packages/targets: `bin/agent crates [FILTER]` or `cargo metadata --locked --offline --no-deps`. Verify `Cargo.lock`: `cargo metadata --locked --offline >/dev/null` (**omit `--no-deps`**).
