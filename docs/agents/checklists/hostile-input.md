# Untrusted input and files

Treat every external client, IPC/RPC peer, file, URI, and path as hostile. Every item needs a test that fails if the guard is removed.

- **No check-then-use (TOCTOU).** Act through directory handles opened with `O_NOFOLLOW`, never by path twice (especially uploads, thumbnails, caches, and shared directories). Linux `open("link/", O_DIRECTORY | O_NOFOLLOW)` follows the symlink: strip trailing `/` and `/.` first. *Test:* swap path to symlink between steps, also passing `link/` and `link/.` -> symlink rejected, nothing outside root changes.
- **No silent overwrites.** Use atomic non-replacing renames (e.g. `RENAME_NOREPLACE`). *Test:* existing target -> rename fails, bytes intact.
- **Capped client/peer memory.** Cap connections, pending queues, message bodies, frame sizes, and decompressed output. *Test:* send `cap + 1` -> extra refused, memory flat.
- **Checked arithmetic.** Use checked math for buffer offsets, strides, `width * height * bpp`, casts, and sums. *Test:* max integer values, `size - 1`, valid offset + huge length.
- **Cheap checks first.** Validate lengths, versions, credentials, and permissions (auth tokens, roles, restrictive runtime dir modes like `0700`) before decoding, decompression, or allocation. *Test:* invalid caller rejected at constant cost.
- **No ignored errors.** Never swallow errors with defaults or ignored results on IO, IPC, network, or parser calls. *Test:* inject failure -> caller sees it.
- **Hostile parsers.** Cover wire protocols, config/theme files, metadata, MIME, images/SVGs. *Test:* empty, truncated, 1 byte over limit, duplicate/unknown fields, random bytes -> error, never panic or hang.
- **Safe names/paths.** Reject `..`, absolute paths, empty names, separators, NUL, and overlong names before touching disk.
- **Atomic writes.** Write temp file in same dir, `fsync`, rename. *Test:* kill after each step -> old or new file is whole.

**Siblings:** list every other external client, IPC, RPC, or file input of the same kind checked.

## Lock-in
1. **Guards:** hostile CI tests failing without the check (auth, `cap+1`, `O_NOFOLLOW`, math, parsing, rollback).
2. **Doc (`docs/architecture/security-invariants.md`):** `ID/file:line | Control & threat | Guard`.
3. **Marker:** `// SEC: S-01 — <reason>; <test>`.

Preserve by default; weakening/removal needs contract flag, `lead`/user approval, equal/stronger replacement, and doc update together.
