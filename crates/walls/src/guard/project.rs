//! The project of a call and its paths: which checkout or copy it is, and what its list of tasks says.

use super::{bytes, env, home, join, path};
use crate::json::{self, Value};
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

pub fn real(file: &Path) -> PathBuf {
    let mut left: Vec<Vec<u8>> = bytes(file).split(|&c| c == b'/').rev().map(<[u8]>::to_vec).collect();
    let mut done: Vec<u8> = if file.is_absolute() { Vec::new() } else { std::env::current_dir().map(|at| at.into_os_string().into_vec()).unwrap_or_default() };
    if done == b"/" {
        done.clear();
    }
    let mut links = 0;
    while let Some(part) = left.pop() {
        match part.as_slice() {
            b"" | b"." => {}
            b".." => done.truncate(memchr::memrchr(b'/', &done).unwrap_or(0)),
            _ => {
                let next = [&done, b"/".as_slice(), &part].concat();
                match fs::read_link(path(&next)) {
                    Ok(target) if links < 40 => {
                        links += 1;
                        if target.is_absolute() {
                            done.clear();
                        }
                        left.extend(bytes(&target).split(|&c| c == b'/').rev().map(<[u8]>::to_vec));
                    }
                    _ => done = next,
                }
            }
        }
    }
    if done.is_empty() {
        done.push(b'/');
    }
    path(&done)
}

/// As joining two paths of `pathlib`: "." and doubled slashes go, ".." stays.
pub(super) fn child(folder: &Path, name: &[u8]) -> PathBuf {
    let whole = if name.first() == Some(&b'/') { name.to_vec() } else { [bytes(folder), b"/", name].concat() };
    let parts: Vec<&[u8]> = whole.split(|&c| c == b'/').filter(|part| !part.is_empty() && *part != b".").collect();
    let mut out = if whole.first() == Some(&b'/') { b"/".to_vec() } else { Vec::new() };
    out.extend(parts.join(&b'/'));
    if out.is_empty() {
        out.push(b'.');
    }
    path(&out)
}

/// As `Path.parent`: the last part off, as written.
pub(super) fn parent(file: &Path) -> PathBuf {
    let text = bytes(file);
    match memchr::memrchr(b'/', text) {
        Some(0) => path(b"/"),
        Some(cut) => path(&text[..cut]),
        None => path(b"."),
    }
}

pub(super) fn caches() -> PathBuf {
    env("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".cache"))
}

/// The .git of the project under `agent task` around one of these folders, the checkout or a worker's copy, and the folder of its copies.
/// The outer nothing: a copy that cannot be read, so nothing can be decided.
#[allow(clippy::type_complexity)]
pub(super) fn project_of(folders: impl IntoIterator<Item = PathBuf>) -> Option<Option<(PathBuf, PathBuf)>> {
    let mut cache = None;
    for folder in folders {
        if folder.as_os_str().is_empty() {
            continue;
        }
        let mut at = real(&folder);
        while at != Path::new("/") && !join(&at, ".git").exists() {
            at = parent(&at);
        }
        if at == Path::new("/") {
            continue;
        }
        let cache = cache.get_or_insert_with(|| [bytes(&real(&caches())), b"/agent-harness/"].concat());
        let mut gitdir = join(&at, ".git");
        if bytes(&at).starts_with(cache) && gitdir.is_file() {
            let link = fs::read(&gitdir).ok()?;
            let named = memchr::memmem::find(&link, b"gitdir: ").map_or(&link[..0], |cut| link[cut + 8..].trim_ascii());
            gitdir = parent(&parent(&real(&child(&at, named))));
        } else if !join(&at, ".agent.toml").is_file() {
            continue;
        }
        if join(&gitdir, "agent/tasks.json").is_file() {
            let whole = bytes(&gitdir);
            let top = match whole.strip_suffix(b"/.git") {
                Some(top) => top,
                None => whole.strip_suffix(b".git").unwrap_or(whole),
            };
            let name = top.rsplit(|&c| c == b'/').next().unwrap_or_default();
            let slots = path(&[cache, name, format!("-{:08x}", sha1(whole)[0]).as_bytes()].concat());
            return Some(Some((gitdir, slots)));
        }
    }
    Some(None)
}

/// The SHA-1; its first four bytes name the folder of a project's copies.
pub(super) fn sha1(text: &[u8]) -> [u32; 5] {
    let mut state: [u32; 5] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0];
    let mut data = text.to_vec();
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&(text.len() as u64 * 8).to_be_bytes());
    for block in data.chunks_exact(64) {
        let mut words = [0u32; 80];
        for (word, four) in words.iter_mut().zip(block.chunks_exact(4)) {
            *word = u32::from_be_bytes([four[0], four[1], four[2], four[3]]);
        }
        for at in 16..80 {
            words[at] = (words[at - 3] ^ words[at - 8] ^ words[at - 14] ^ words[at - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = state;
        for (at, &word) in words.iter().enumerate() {
            let (mixed, constant) = match at {
                0..=19 => ((b & c) | (!b & d), 0x5a827999),
                20..=39 => (b ^ c ^ d, 0x6ed9eba1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1bbcdc),
                _ => (b ^ c ^ d, 0xca62c1d6),
            };
            let next = a.rotate_left(5).wrapping_add(mixed).wrapping_add(e).wrapping_add(constant).wrapping_add(word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
        }
        for (held, new) in state.iter_mut().zip([a, b, c, d, e]) {
            *held = held.wrapping_add(new);
        }
    }
    state
}

pub(super) fn book(file: &Path) -> Option<Value> {
    json::parse(&fs::read(file).ok()?)
}

pub(super) fn thread() -> Vec<u8> {
    std::env::var_os("T3CODE_THREAD_ID").unwrap_or_default().into_vec()
}

pub(super) fn listed(list: Option<&Value>, item: &Value) -> bool {
    match list {
        Some(Value::Arr(items)) => items.iter().any(|each| each.same(item)),
        Some(Value::Str(text)) => item.str().is_some_and(|word| word.is_empty() || memchr::memmem::find(text, word).is_some()),
        _ => false,
    }
}

/// Whether a pause ends this agent here: a worker whose task it stopped, or one that stands in a copy. Never the manager.
/// Nothing: the list cannot be read.
pub(super) fn paused(gitdir: &Path, slots: &Path, given: &Value, cwd: &Path) -> Option<bool> {
    if !join(slots, "paused").exists() {
        return Some(false);
    }
    let book @ Value::Obj(_) = book(&join(gitdir, "agent/tasks.json"))? else { return None };
    let mut who = thread();
    if let Some(agent) = given.get("agent_id").filter(|value| value.truthy()) {
        who.push(b':');
        who.extend_from_slice(&agent.str().map(<[u8]>::to_vec).unwrap_or_else(|| json::dump(agent, false)));
    }
    let manager = !who.is_empty() && book.get("manager").and_then(Value::str) == Some(&who);
    if manager || !book.get("paused").is_some_and(Value::truthy) {
        return Some(false);
    }
    let stopped = !who.is_empty() && listed(book.get("stopped"), &Value::text(&who));
    Some(stopped || bytes(&real(cwd)).starts_with(&[bytes(slots), b"/"].concat()))
}

/// Whether what this command writes to the user's settings goes with its room: a helper's, one that stands in a copy,
/// and that of a thread that somebody started (T3 delegated it, or it took work of the list) and that does not lead.
/// Anyone else is the lead or the user's own chat, whose writes arrive.
pub(crate) fn settings_go(gitdir: &Path, slots: &Path, agent: &str, cwd: &Path) -> bool {
    if !agent.is_empty() || bytes(&real(cwd)).starts_with(&[bytes(&real(slots)), b"/"].concat()) {
        return true;
    }
    let thread = thread();
    let Ok(thread) = std::str::from_utf8(&thread) else { return false };
    let book = book(&join(gitdir, "agent/tasks.json"));
    let of = |name| book.as_ref().and_then(|book| book.get(name));
    let leads = of("manager").and_then(Value::str) == Some(thread.as_bytes());
    let started = thread.starts_with(agent_base::DELEGATED) || took(book.as_ref(), thread.as_bytes());
    !thread.is_empty() && !leads && started
}

/// Whether another thread sent this one for a part of its work.
pub(super) fn delegated() -> bool {
    thread().starts_with(agent_base::DELEGATED.as_bytes())
}

/// Whether this agent has to read the code itself: one that was delegated, or that builds or reviews a bundle here. Never the lead.
pub(super) fn looks_itself(folders: impl IntoIterator<Item = PathBuf>, session: &[u8]) -> bool {
    if delegated() {
        return true;
    }
    let thread = thread();
    let Some(Some((gitdir, _))) = project_of(folders) else { return false };
    let book = book(&join(&gitdir, "agent/tasks.json"));
    let me = if thread.is_empty() { session } else { &thread };
    let is = |of: Option<&Value>, name: &str| of.and_then(|of| of.get(name)).and_then(Value::str) == Some(me);
    let reviews = matches!(book.as_ref().and_then(|book| book.get("tasks")), Some(Value::Arr(tasks)) if tasks.iter().any(|task| is(Some(task), "reviewer")));
    !me.is_empty() && !is(book.as_ref(), "manager") && (reviews || took(book.as_ref(), me))
}

/// Whether this thread has been a worker of any bundle on the list.
fn took(book: Option<&Value>, thread: &[u8]) -> bool {
    let all = |of: Option<&Value>, name: &str| match of.and_then(|of| of.get(name)) {
        Some(Value::Arr(all)) => all.clone(),
        _ => Vec::new(),
    };
    all(book, "tasks").iter().any(|task| all(Some(task), "tries").iter().any(|one| one.get("who").and_then(Value::str) == Some(thread)))
}

/// The main checkout around this path when its work goes through `agent task`, else nothing. The copies of workers are no main checkout.
pub(super) fn checkout_of(folder: &Path, copies: &Path) -> Option<PathBuf> {
    if folder != copies && folder.starts_with(copies) {
        return None;
    }
    let root = folder.ancestors().find(|each| join(each, ".git").exists())?;
    (join(root, ".git/agent/tasks.json").is_file() && join(root, ".agent.toml").is_file()).then(|| root.to_path_buf())
}
