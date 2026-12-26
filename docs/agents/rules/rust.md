# Rust iteration speed

For Rust repositories (`Cargo.toml`). `lead` puts this page in Rust `worker`/`runner` briefs (`scout`/`reviewer` skip it); crate layout and quality: [rust-crates](rust-crates.md).

## Worktrees and builds

- **Per-worktree `target/` only — never share one `CARGO_TARGET_DIR`:** branches link each other's `.rlibs` (phantom `E0599`/`E0063`, constant invalidation). Seed a fresh `target/` only via copy-on-write reflinks (`cp -a --reflink=always` / `cp -Rc`), never hardlinks (`cp -al`). Else (ext4), keep per-area worktrees across waves, or run non-build tools (`typos`, `rustfmt`, `git`) without the warm-start copy.
- `bin/agent run`/`check` auto-enables `sccache` (when installed), `CARGO_INCREMENTAL=0`, disk-scaled `SCCACHE_CACHE_SIZE`, and shared-host `flock` serialization (not on multi-VM cloud; override: `HARNESS_CARGO_LOCK=1|0`). Raw `cargo` wrappers lock `"${XDG_CACHE_HOME:-$HOME/.cache}/agent-logs/cargo-build.lock"` with `flock -o` (`--close`), so children cannot inherit the lock and deadlock workers.
- With `sccache` on >=12-core hosts, raw wrappers may run 2 lightweight builds: `flock -o -s LOCK flock -o LOCK.1 cargo …` (second slot `LOCK.2`). Workspace gates and benchmarks stay exclusive (`flock -o LOCK`).
- By default `sccache` skips `bin`, `proc-macro`, `clippy-driver`, and errors on `CARGO_INCREMENTAL=1` (use `CARGO_INCREMENTAL=0`); `-Zthreads=0` or `-Zshare-generics=y` lower or reject hits. A hybrid `rustc-wrapper` must gate by crate type, expand or bypass `@` response files, and bypass `build_script_*`.
- Use `mold` on Linux (`lld` fallback). Pre-warm `sccache` on `main` per wave. Align `--all-features`, features and `RUSTFLAGS` across dev, prebuild and gate.

## Worker inner loop

- Iterate with `cargo check -p <crate> --lib`; end with one `cargo clippy --no-deps -p <crate> --tests -- -D warnings`.
- Test `-p <crate> --lib` plus affected `--test <name>`, avoiding unused binaries: `cargo nextest run` when installed (process per test: no shared allocator/state flakes or `--test-threads=1`; exposes order coupling), else `cargo test`. Changed doctests: `cargo test --doc -p <crate>`.
- Pass `--keep-going` to multi-crate `clippy` and pre-review gates, `--no-fail-fast` to multi-crate `nextest` gates: all failures, one pass.
- Workers never build or test the whole workspace; the warm `runner` owns dependents and `<project-gate>`.

## Manifests, scripts, tests

- Group integration tests under `tests/<suite>/main.rs`, not many top-level `tests/*.rs` binaries.
- Every `build.rs` emitting `cargo::rerun-if-*` must also emit `cargo::rerun-if-changed=build.rs` and watch narrow inputs only—never workspace `Cargo.toml` or wide asset trees.
- Keep [`*-api`](rust-crates.md) thin, drop unused deps, keep test deps in `[dev-dependencies]`, avoid feature unification, and keep `[profile.dev.package."*"]` selective on low-core VMs.
- List packages/targets: `bin/agent crates [FILTER]` or `cargo metadata --locked --offline --no-deps`.
- Verify `Cargo.lock`: `cargo metadata --locked --offline >/dev/null`, **omitting `--no-deps`**, which misses transitive lockfile drift.
