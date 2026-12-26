# Untrusted input and files

Treat every external client, IPC/RPC peer, file, URI, and path as hostile. Every guard needs a test that fails if removed.

- **No check-then-use (TOCTOU):** act through directory handles opened with `O_NOFOLLOW`, never by path twice. On Linux, strip trailing `/` and `/.` before `open(..., O_DIRECTORY | O_NOFOLLOW)`. *Test:* swap path to symlink between steps (including `link/` and `link/.`) → rejected, nothing outside root changes.
- **No silent overwrites:** use non-replacing renames (`RENAME_NOREPLACE`). *Test:* existing target → fails, bytes intact.
- **Capped memory:** cap connections, queues, message bodies, frames, and decompressed output. *Test:* `cap + 1` → refused, flat memory.
- **Checked arithmetic:** use checked math for offsets, strides, `width * height * bpp`, casts, and sums. *Test:* max ints, `size - 1`, valid offset + huge length.
- **Cheap checks first:** validate lengths, versions, auth/roles, and permissions (`0700`) before decoding or allocating. *Test:* invalid caller rejected at constant cost.
- **No ignored errors:** never hide IO, IPC, network, or parser errors behind defaults. *Test:* inject failure → caller sees it.
- **Hostile parsers:** cover wire protocols, configs, themes, metadata, MIME, images/SVGs. *Test:* empty, truncated, `limit + 1`, duplicate/unknown fields, random bytes → error, never panic/hang.
- **Safe names/paths:** reject `..`, absolute paths, empty names, separators, NUL, and overlong names before touching disk.
- **Atomic writes:** temp file in same dir → `fsync` → rename. *Test:* fail after each step → old or new file stays whole.

**Siblings:** list every other external input of the same kind checked.

## Lock-in
1. **Guards:** CI tests failing without the check.
2. **Doc (`docs/architecture/security-invariants.md`):** `ID/file:line | Control & threat | Guard`.
3. **Marker:** `// SEC: S-01 — <reason>; <test>`.

Weakening/removal needs contract flag, `lead`/user approval, equal/stronger replacement, and doc update together.
