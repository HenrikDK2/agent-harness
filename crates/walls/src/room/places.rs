//! Where the project, its copies and the caches are.

use std::ffi::{OsStr, OsString};
use std::fs::{self};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub(super) fn set(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty())
}

pub(super) fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub(super) fn text(path: impl AsRef<Path>) -> String {
    String::from_utf8(fs::read(path).unwrap_or_default()).unwrap_or_else(|odd| String::from_utf8_lossy(odd.as_bytes()).into_owned())
}

/// The user's cache folder, as these variables name it.
pub(super) fn caches(cache: Option<OsString>, home: Option<OsString>) -> PathBuf {
    let named = cache.map(PathBuf::from).unwrap_or_else(|| PathBuf::from(home.unwrap_or_else(|| "/".into())).join(".cache"));
    real(&named)
}

pub(super) fn own_caches() -> PathBuf {
    caches(set("XDG_CACHE_HOME"), set("HOME"))
}

/// The checkout that a `.git` belongs to, or nothing for a bare repository.
pub(super) fn checkout_of(gitdir: &Path) -> Option<&Path> {
    gitdir.file_name().is_some_and(|name| name == ".git").then(|| gitdir.parent()).flatten()
}

/// Where the copies of this project are, as the task code names them.
pub(super) fn slots(gitdir: &Path, caches: &Path) -> PathBuf {
    let of = checkout_of(gitdir).unwrap_or(gitdir).file_name().unwrap_or_default().to_string_lossy().into_owned();
    let of = if checkout_of(gitdir).is_some() { of } else { of.strip_suffix(".git").unwrap_or(&of).to_string() };
    let sum = sha1(gitdir.as_os_str().as_bytes());
    caches.join("agent-harness").join(format!("{of}-{:02x}{:02x}{:02x}{:02x}", sum[0], sum[1], sum[2], sum[3]))
}

/// The folder that a command works in: where it starts, or the copy that it goes to first, as an app may start each command
/// in the same place.
pub(super) fn begins_in(slots: &Path, command: &[u8]) -> PathBuf {
    let here = std::env::current_dir().unwrap_or_default();
    let said = String::from_utf8_lossy(command);
    let Some(rest) = said.trim_start().strip_prefix("cd ").map(str::trim_start).filter(|_| !here.starts_with(slots)) else { return here };
    let to = match rest.chars().next() {
        Some(quote @ ('"' | '\'')) => rest[1..].split(quote).next(),
        _ => rest.split(|c: char| c.is_whitespace() || ";&|".contains(c)).next(),
    };
    let home = std::env::var("HOME").unwrap_or_default();
    let to = to.unwrap_or_default();
    let to = ["~/", "$HOME/", "${HOME}/"].iter().find_map(|start| to.strip_prefix(start)).map_or(PathBuf::from(to), |rest| Path::new(&home).join(rest));
    if to.starts_with(slots) { to } else { here }
}

/// The temporary folder of the copy that `here` is in, or of all else of this project.
pub(super) fn temporary_of(slots: &Path, here: &Path) -> PathBuf {
    let name = here.strip_prefix(slots).ok().and_then(|below| below.components().next()).map(|first| first.as_os_str().to_string_lossy().into_owned());
    let copy = name.map(|name| name.strip_prefix("scratch-").map(String::from).unwrap_or(name)).filter(|name| !name.is_empty() && name.bytes().all(|c| c.is_ascii_digit()));
    agent_base::tmp::of(slots, copy.as_deref().unwrap_or("other"))
}

/// Where the room of this process keeps what it writes to the user's settings. Hidden, so `rm $TMPDIR/*` leaves it.
pub(super) fn own_upper(slots: &Path, pid: i32) -> PathBuf {
    temporary_of(slots, &std::env::current_dir().unwrap_or_default()).join(format!(".own-{pid}"))
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut state: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut all = data.to_vec();
    all.push(0x80);
    all.resize(all.len() + (120 - all.len() % 64) % 64, 0);
    all.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in all.chunks_exact(64) {
        let mut words = [0u32; 80];
        for at in 0..80 {
            words[at] = match at {
                0..=15 => u32::from_be_bytes(block[at * 4..at * 4 + 4].try_into().unwrap_or_default()),
                _ => (words[at - 3] ^ words[at - 8] ^ words[at - 14] ^ words[at - 16]).rotate_left(1),
            };
        }
        let [mut a, mut b, mut c, mut d, mut e] = state;
        for (at, word) in words.iter().enumerate() {
            let (mix, add) = match at {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let next = a.rotate_left(5).wrapping_add(mix).wrapping_add(e).wrapping_add(add).wrapping_add(*word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
        }
        for (kept, new) in state.iter_mut().zip([a, b, c, d, e]) {
            *kept = kept.wrapping_add(new);
        }
    }
    let mut out = [0; 20];
    for (part, word) in out.chunks_exact_mut(4).zip(state) {
        part.copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// A short value of .agent.toml, as a list, as the task code's quick reading of it.
pub(super) fn setting(checkout: Option<&Path>, name: &str) -> Vec<String> {
    let said = checkout.map(|top| text(top.join(".agent.toml"))).unwrap_or_default();
    for line in said.lines() {
        let (key, value) = line.split_once('=').unwrap_or((line, ""));
        if key.trim() == name {
            let value = value.split('#').next().unwrap_or_default().trim_matches([' ', '[', ']']);
            return value.split(',').map(|each| each.trim_matches([' ', '\'', '"']).to_string()).filter(|word| !word.is_empty()).collect();
        }
    }
    Vec::new()
}

pub(super) fn words_of(file: impl AsRef<Path>) -> Vec<Vec<u8>> {
    let mut found: Vec<Vec<u8>> = fs::read(file).unwrap_or_default().split(|&c| c == 0).map(<[u8]>::to_vec).collect();
    found.pop();
    found
}

pub(super) fn path_of(word: &[u8]) -> PathBuf {
    PathBuf::from(OsStr::from_bytes(word))
}
