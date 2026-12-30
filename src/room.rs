//! The room: what an agent of a project under `agent task` runs, runs where the computer itself says no, however the
//! command is written. Read-only there: the main checkout and what decides about main. Not there: the screen, and what
//! starts programs outside. `agent task` alone runs outside, for whoever made the room.
//!
//!   agent room run GITDIR AGENT COMMAND   what the guard makes of an agent's command
//!   agent room only GITDIR COMMAND              a proof or a check
//!
//! `run` is the process that the app started. It moves into the room itself, and under it a keeper takes the last step
//! (a user namespace that cannot undo the mounts, Landlock) and runs the shell. The daemon watches it and runs its
//! `agent task`. A daemon that dies changes nothing about the walls or the exit code: `run` watches itself until there
//! is a daemon again. Where no daemon can be, `run` stays outside and does the daemon's part for its one command.

use crate::client::{self, Said};
use crate::{daemon, json, sys, waste};
use std::collections::{BTreeSet, HashSet};
use std::ffi::{CString, OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Looked at first after this long, then once a second: nothing for shorter commands.
const FIRST_LOOK: Duration = Duration::from_millis(200);
const LOOK: Duration = Duration::from_secs(1);

// ---------------------------------------------------------------- where things are

fn set(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty())
}

fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn text(path: impl AsRef<Path>) -> String {
    fs::read(path).map(|found| String::from_utf8_lossy(&found).into_owned()).unwrap_or_default()
}

/// The user's cache folder, as these variables name it.
fn caches(cache: Option<OsString>, home: Option<OsString>) -> PathBuf {
    let named = cache.map(PathBuf::from).unwrap_or_else(|| PathBuf::from(home.unwrap_or_else(|| "/".into())).join(".cache"));
    real(&named)
}

fn own_caches() -> PathBuf {
    caches(set("XDG_CACHE_HOME"), set("HOME"))
}

/// The checkout that a `.git` belongs to, or nothing for a bare repository.
fn checkout_of(gitdir: &Path) -> Option<&Path> {
    gitdir.file_name().is_some_and(|name| name == ".git").then(|| gitdir.parent()).flatten()
}

/// Where the copies of this project are, as the task code names them.
fn slots(gitdir: &Path, caches: &Path) -> PathBuf {
    let of = checkout_of(gitdir).unwrap_or(gitdir).file_name().unwrap_or_default().to_string_lossy().into_owned();
    let of = if checkout_of(gitdir).is_some() { of } else { of.strip_suffix(".git").unwrap_or(&of).to_string() };
    let sum = sha1(gitdir.as_os_str().as_bytes());
    caches.join("agent-harness").join(format!("{of}-{:02x}{:02x}{:02x}{:02x}", sum[0], sum[1], sum[2], sum[3]))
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

// ---------------------------------------------------------------- walls

fn failed(what: impl std::fmt::Display) -> String {
    format!("{what}: {}", io::Error::last_os_error().to_string().split(" (os error").next().unwrap_or_default())
}

fn sure(done: libc::c_long, what: impl std::fmt::Display) -> Result<libc::c_long, String> {
    if done < 0 {
        Err(failed(what))
    } else {
        Ok(done)
    }
}

fn mount(source: Option<&Path>, target: &Path, flags: libc::c_ulong, kind: Option<&CString>) -> Result<(), String> {
    let source = source.map(sys::path);
    let pointer = |name: Option<&CString>| name.map_or(std::ptr::null(), |name| name.as_ptr());
    let done = unsafe { libc::mount(pointer(source.as_ref()), sys::path(target).as_ptr(), pointer(kind), flags, std::ptr::null()) };
    sure(done as _, format_args!("mount {}", target.display())).map(drop)
}

/// This path on itself. It can then neither be moved nor, when read-only, written.
fn bind(path: &Path, read_only: bool) -> Result<(), String> {
    mount(Some(path), path, libc::MS_BIND | libc::MS_REC, None)?;
    let mut held: libc::statvfs = unsafe { std::mem::zeroed() };
    sure(unsafe { libc::statvfs(sys::path(path).as_ptr(), &mut held) } as _, format_args!("statvfs {}", path.display()))?;
    // What the folder is mounted with must be kept when it is mounted again: (as statvfs says it, as mount takes it).
    let kept = [(2, 2), (4, 4), (8, 8), (1024, 1024), (2048, 2048), (4096, 1 << 21)];
    let flags = kept.iter().filter(|(seen, _)| held.f_flag & seen != 0).fold(0, |flags, (_, flag)| flags | *flag as libc::c_ulong);
    let read_only = if read_only { libc::MS_RDONLY } else { 0 };
    mount(None, path, libc::MS_REMOUNT | libc::MS_BIND | read_only | flags, None)
}

/// A user namespace in which the user is still themself.
fn own_user(more: libc::c_int) -> Result<(), String> {
    let (uid, gid) = (sys::uid(), unsafe { libc::getgid() });
    sure(unsafe { libc::unshare(libc::CLONE_NEWUSER | more) } as _, "no user namespace")?;
    for (name, said) in [("setgroups", "deny".to_string()), ("uid_map", format!("{uid} {uid} 1")), ("gid_map", format!("{gid} {gid} 1"))] {
        fs::write(format!("/proc/self/{name}"), said).map_err(|why| format!("{name}: {why}"))?;
    }
    Ok(())
}

/// The version of Landlock that this kernel has.
fn landlock() -> libc::c_long {
    unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, 0, 0, 1) }
}

/// A short value of .agent.toml, as a list, as the task code's quick reading of it.
fn setting(checkout: Option<&Path>, name: &str) -> Vec<String> {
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

/// The file that says where main is. A packed one is written out, as only a file of its own can be shut.
fn main_ref(gitdir: &Path, checkout: Option<&Path>) -> Result<PathBuf, String> {
    let packed_refs = text(gitdir.join("packed-refs"));
    let packed = |full: &str| packed_refs.lines().filter(|line| !line.starts_with(['#', '^'])).filter_map(|line| line.split_once(' ')).find(|(_, name)| *name == full).map(|(sum, _)| sum);
    let head = text(gitdir.join("HEAD"));
    let head = head.trim().strip_prefix("ref: refs/heads/").unwrap_or(head.trim()).to_string();
    let mut names = setting(checkout, "main");
    names.extend([text(gitdir.join("agent/main")).trim().to_string(), "main".into(), "master".into(), head]);
    for name in names.iter().filter(|name| !name.is_empty()) {
        let file = gitdir.join("refs/heads").join(name);
        let sum = packed(&format!("refs/heads/{name}"));
        if file.is_file() {
            return Ok(file);
        }
        if let Some(sum) = sum {
            let _ = fs::create_dir_all(file.parent().unwrap_or(gitdir));
            fs::write(&file, format!("{sum}\n")).map_err(|why| format!("{}: {why}", file.display()))?;
            return Ok(file);
        }
    }
    Err("the branch that work goes to is not found".into())
}

/// `packed-refs` is read-only in the room, and git must write it to drop a ref that is in it. So the stash, which the
/// commands of a room do pop, is first given a file of its own, under git's own lock.
fn unpack_stash(gitdir: &Path) {
    let file = gitdir.join("packed-refs");
    if !text(&file).contains(" refs/stash\n") {
        return;
    }
    let lock = gitdir.join("packed-refs.lock");
    let Ok(mut new) = OpenOptions::new().write(true).create_new(true).open(&lock) else { return };
    let said = text(&file);
    let mut rest = String::new();
    let mut taken = None;
    for line in said.split_inclusive('\n') {
        match line.trim_end().split_once(' ') {
            Some((sum, "refs/stash")) => taken = Some(sum.to_string()),
            _ => rest.push_str(line),
        }
    }
    let own = gitdir.join("refs/stash");
    let done = taken.is_some_and(|sum| own.is_file() || fs::write(&own, format!("{sum}\n")).is_ok());
    if !done || new.write_all(rest.as_bytes()).is_err() || fs::rename(&lock, &file).is_err() {
        let _ = fs::remove_file(&lock);
    }
}

/// Where it is kept whether the room can be made here: for this boot, and apart for each sandbox that this may run in.
fn walls_note(folder: &Path) -> PathBuf {
    let space = fs::metadata("/proc/self/ns/user").map(|found| found.ino()).unwrap_or_default();
    folder.join(format!("agent-harness-walls-{space}"))
}

/// Where this process keeps that.
pub fn walls_file() -> PathBuf {
    walls_note(&set("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|folder| folder.is_dir()).unwrap_or_else(own_caches))
}

/// Whether this computer can make the room at all. Some clouds allow no namespaces, and there commands run without it:
/// never stop all agents.
pub fn walls() -> bool {
    let note = walls_file();
    let folder = note.parent().map(Path::to_path_buf).unwrap_or_default();
    let boot = text("/proc/sys/kernel/random/boot_id").trim().to_string();
    let known = text(&note);
    let mut known = known.split_whitespace();
    if known.next() == Some(&boot) {
        return known.next() == Some("yes");
    }
    // Tried in a process of its own, as there is no way back out.
    let child = unsafe { libc::fork() };
    if child == 0 {
        let can = own_user(libc::CLONE_NEWNS).and_then(|()| mount(None, Path::new("/"), libc::MS_REC | libc::MS_PRIVATE, None)).and_then(|()| own_user(0));
        unsafe { libc::_exit((can.is_err() || landlock() < 6) as i32) };
    }
    let mut status = 1;
    sys::again(|| unsafe { libc::waitpid(child, &mut status, 0) as isize }).ok();
    let can = child > 0 && status == 0;
    let _ = fs::create_dir_all(&folder);
    let _ = fs::write(note, format!("{boot} {}\n", if can { "yes" } else { "no" }));
    can
}

// ---------------------------------------------------------------- what could make something run outside

/// `..` and `.` taken out by the letters, as after a link has been followed.
fn lexical(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => drop(plain.pop()),
            other => plain.push(other),
        }
    }
    plain
}

#[derive(Default)]
struct Held {
    folders: BTreeSet<PathBuf>,
    links: BTreeSet<PathBuf>,
    files: BTreeSet<PathBuf>,
}

impl Held {
    fn walk(&mut self, path: &Path) {
        // Also links that go in a circle.
        if !path.exists() {
            return;
        }
        let parts: Vec<Component> = path.components().collect();
        let mut at = PathBuf::new();
        for (number, part) in parts.iter().enumerate() {
            let parent = at.clone();
            at.push(part);
            if number == 0 {
                continue;
            }
            let link = at.is_symlink();
            let movable = unsafe { libc::access(sys::path(&parent).as_ptr(), libc::W_OK) } == 0;
            if movable && (link || number + 1 < parts.len()) {
                if link { &mut self.links } else { &mut self.folders }.insert(at.clone());
            }
            if link {
                let Ok(to) = fs::read_link(&at) else { return };
                let mut next = parent.join(to);
                next.extend(&parts[number + 1..]);
                return self.walk(&lexical(&next));
            }
        }
        // Not a device, as /dev/null is where settings are switched off.
        if at.is_file() || at.is_dir() {
            self.files.insert(at);
        }
    }
}

/// A folder on the way to what is shut becomes a mount: written as before, but it cannot be moved away and another put
/// in its place.
fn pin(folder: &Path) -> Result<(), String> {
    let mut now: libc::statvfs = unsafe { std::mem::zeroed() };
    sure(unsafe { libc::statvfs(sys::path(folder).as_ptr(), &mut now) } as _, format_args!("statvfs {}", folder.display()))?;
    bind(folder, now.f_flag & libc::ST_RDONLY != 0)
}

/// Read-only, with every folder and link on the way held in place. Whoever is outside can still replace such a file.
fn hold(paths: &[PathBuf]) -> Result<(), String> {
    let mut held = Held::default();
    for path in paths {
        held.walk(&lexical(path));
    }
    // Each once and from the top, as a mount takes those below it along. A folder is written as before.
    held.folders.iter().try_for_each(|folder| pin(folder))?;
    // A mount on the link itself, which only the newer calls can make.
    for link in &held.links {
        let name = sys::path(link);
        let flags = 1 | libc::AT_SYMLINK_NOFOLLOW | libc::O_CLOEXEC;
        let tree = sure(unsafe { libc::syscall(libc::SYS_open_tree, libc::AT_FDCWD, name.as_ptr(), flags) }, format_args!("open {}", link.display()))?;
        let tree = unsafe { File::from_raw_fd(tree as RawFd) };
        let done = unsafe { libc::syscall(libc::SYS_move_mount, tree.as_raw_fd(), c"".as_ptr(), libc::AT_FDCWD, name.as_ptr(), 4) };
        sure(done, format_args!("mount {}", link.display()))?;
    }
    held.files.iter().try_for_each(|file| bind(file, true))
}

/// What git's settings in this file name: another file of settings, or a folder of hooks.
fn named_in(file: &Path) -> Vec<(bool, PathBuf)> {
    let mut found = Vec::new();
    let mut section = String::new();
    for line in text(file).lines() {
        let mut line = line.trim();
        if let Some((head, rest)) = line.strip_prefix('[').and_then(|line| line.split_once(']')) {
            section = head.split([' ', '"']).next().unwrap_or_default().to_lowercase();
            line = rest.trim();
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim().to_lowercase();
        let hooks = section == "core" && key == "hookspath";
        if !hooks && !(matches!(section.as_str(), "include" | "includeif") && key == "path") {
            continue;
        }
        let value = value.split([';', '#']).next().unwrap_or_default().trim().trim_matches('"');
        let path = match value.strip_prefix("~/") {
            Some(below) => PathBuf::from(set("HOME").unwrap_or_default()).join(below),
            // A folder of hooks that is not said from the top lies in the checkout.
            None if hooks && !value.starts_with('/') => continue,
            None => file.parent().unwrap_or(Path::new("/")).join(value),
        };
        found.push((hooks, path));
    }
    found
}

/// Made, empty, so that none inside can write it first. Only in a folder that is there.
fn make_sure(file: &Path) {
    if file.parent().is_some_and(Path::is_dir) && !file.is_symlink() {
        let said: &[u8] = if file.extension().is_some_and(|end| end == "json") { b"{}\n" } else { b"" };
        if let Ok(mut made) = OpenOptions::new().write(true).create_new(true).open(file) {
            let _ = made.write_all(said);
        }
    }
}

/// The files of the user that could switch the walls off: the hooks of the apps, the installed harness, and git's settings
/// for all projects, with what those include.
fn switches(gitdir: &Path) -> Vec<PathBuf> {
    let home = PathBuf::from(set("HOME").unwrap_or_else(|| "/".into()));
    let config = set("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from);
    let folders = |usual: &str, variable: &str| [Some(home.join(usual)), set(variable).map(PathBuf::from)].into_iter().flatten().collect::<Vec<_>>();
    let mut apps: Vec<PathBuf> = folders(".claude", "CLAUDE_CONFIG_DIR").iter().map(|folder| folder.join("settings.json")).collect();
    for folder in folders(".codex", "CODEX_HOME") {
        apps.extend(["hooks.json", "config.toml"].map(|name| folder.join(name)));
    }
    apps.push(home.join(".gemini/config/hooks.json"));
    // Problems of the harness: nobody inside hides or makes up one.
    let state = home.join(".local/state/agent-harness");
    for folder in [&config.join("git"), &state] {
        let _ = fs::create_dir_all(folder);
    }
    let mut own = vec![home.join(".gitconfig"), config.join("git/config")];
    own.extend(set("GIT_CONFIG_GLOBAL").map(PathBuf::from));
    apps.iter().chain(&own).for_each(|file| make_sure(file));
    let mut read: Vec<PathBuf> = own.clone();
    read.push(gitdir.join("config"));
    let mut next = 0;
    // The number is a bound for settings that include each other.
    while next < read.len() && next < 40 {
        for (hooks, path) in named_in(&read[next].clone()) {
            if hooks {
                let _ = fs::create_dir_all(&path);
                own.push(path);
            } else {
                // The checkout is read-only as it is, and gets no new file. Its `.git` is not.
                let plain = lexical(&path);
                if plain.starts_with(gitdir) || !checkout_of(gitdir).is_some_and(|top| plain.starts_with(top)) {
                    make_sure(&path);
                }
                own.push(path.clone());
                read.push(path);
            }
        }
        next += 1;
    }
    let installed = [home.join(".config/agent-harness"), config.join("agent-harness"), home.join(".local/bin/agent"), state];
    apps.into_iter().chain(own).chain(installed).collect()
}

/// The folders in this one.
fn folders_in(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).into_iter().flatten().flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())).map(|entry| entry.path()).collect()
}

/// The git folders of the submodules in this folder of modules, also those of submodules in submodules.
fn modules(folder: &Path) -> Vec<PathBuf> {
    let mut look = vec![folder.to_path_buf()];
    let mut found = Vec::new();
    while let Some(folder) = look.pop() {
        for inner in folders_in(&folder) {
            if inner.join("HEAD").is_file() {
                look.push(inner.join("modules"));
                found.push(inner);
            } else {
                // A name with a slash.
                look.push(inner);
            }
        }
    }
    found
}

/// A repository folder that has no `commondir` gets one that says: here. One that is missing cannot be shut, and it says
/// where git reads the settings. A wrong one is put right.
fn point_here(folder: &Path) -> Result<PathBuf, String> {
    let file = folder.join("commondir");
    let said = text(&file);
    if said.is_empty() || fs::canonicalize(folder.join(said.trim())).ok() != fs::canonicalize(folder).ok() {
        fs::write(&file, ".\n").map_err(|why| format!("{}: {why}", file.display()))?;
    }
    Ok(file)
}

/// The copies that this command works in, each with its folder under `.git/worktrees`: the one it starts in, also one
/// that an app made for its thread, and those of the running tasks of this agent. Where the owner cannot be told, as with
/// `shared`, a running task's copy stays open.
fn works_in(gitdir: &Path, slots: &Path, agent: &str, here: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut copies = BTreeSet::new();
    match here.strip_prefix(slots) {
        Ok(below) => copies.extend(below.components().next().map(|name| slots.join(name))),
        Err(_) => copies.extend(here.ancestors().find(|at| at.join(".git").exists()).map(Path::to_path_buf)),
    }
    if let Some(book) = json::parse(text(gitdir.join("agent/tasks.json")).as_bytes()) {
        let shared = book.get("shared").is_some_and(json::Value::truthy);
        let thread = if shared { String::new() } else { std::env::var("T3CODE_THREAD_ID").unwrap_or_default() };
        // As the task code says who someone is.
        let me = if agent.is_empty() { thread } else { format!("{thread}:{agent}") };
        if let Some(json::Value::Arr(tasks)) = book.get("tasks") {
            for task in tasks {
                let who = match task.get("tries") {
                    Some(json::Value::Arr(tries)) => tries.last().and_then(|last| last.get("who")).and_then(json::Value::str),
                    _ => None,
                };
                let slot = match task.get("slot") {
                    Some(json::Value::Int(slot)) => slot.clone(),
                    _ => continue,
                };
                if task.get("state").and_then(json::Value::str) == Some(b"running") && (shared || who.is_some_and(|who| who.is_empty() || who == me.as_bytes())) {
                    copies.insert(slots.join(slot));
                }
            }
        }
    }
    let of_git = |copy: PathBuf| {
        let dot = copy.join(".git");
        let folder = fs::canonicalize(copy.join(text(&dot).trim().strip_prefix("gitdir: ")?)).ok()?;
        // And git's own entry names this copy, or any file could have one opened.
        let back = folder.join(text(folder.join("gitdir")).trim());
        (folder.parent() == Some(&gitdir.join("worktrees")) && real(&back) == real(&dot)).then_some((copy, folder))
    };
    copies.into_iter().filter_map(of_git).collect()
}

/// What says where a repository or its settings are: git outside runs what those name. So the folders of all copies and
/// of all submodules are read-only, each with one mount however many there are, and what the command works in is opened
/// again, with what points elsewhere held in it.
#[derive(Default)]
struct Pointers {
    shut: Vec<PathBuf>,
    open: Vec<PathBuf>,
    /// The folder that stays writable, and what is read-only in it.
    held: Vec<(PathBuf, PathBuf)>,
}

fn pointers(gitdir: &Path, slots: &Path, agent: &str, here: &Path) -> Result<Pointers, String> {
    let mut found = Pointers::default();
    for folder in [slots.to_path_buf(), gitdir.join("worktrees"), gitdir.join("modules")] {
        fs::create_dir_all(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        found.shut.push(folder);
    }
    found.shut.push(point_here(gitdir)?);
    // With this on, each folder of the repository has settings of its own too.
    let each_has_own = |config: PathBuf| text(config).to_lowercase().contains("worktreeconfig");
    let apart = each_has_own(gitdir.join("config"));
    let own = |folder: &Path, apart: bool| {
        let file = folder.join("config.worktree");
        if apart {
            let _ = OpenOptions::new().append(true).create(true).open(&file);
        }
        file
    };
    found.shut.push(own(gitdir, apart));
    for (copy, folder) in works_in(gitdir, slots, agent, here) {
        found.held.push((copy.clone(), copy.join(".git")));
        for file in [folder.join("commondir"), folder.join("gitdir"), own(&folder, apart)] {
            found.held.push((folder.clone(), file));
        }
        for module in modules(&folder.join("modules")) {
            let config = module.join("config");
            let _ = fs::create_dir_all(module.join("hooks"));
            for file in [point_here(&module)?, config.clone(), own(&module, each_has_own(config.clone())), module.join("hooks")] {
                found.held.push((folder.clone(), file));
            }
            let top = text(&config).lines().filter_map(|line| line.split_once('=')).find(|(key, _)| key.trim() == "worktree").map(|(_, top)| top.trim().to_string());
            found.held.extend(top.map(|top| (copy.clone(), lexical(&module.join(top).join(".git")))));
        }
        let name = copy.file_name().unwrap_or_default().to_string_lossy().into_owned();
        found.open.extend([copy, folder, slots.join(format!("scratch-{name}"))]);
    }
    Ok(found)
}

/// What the app's shell says about the screen, read before it is taken out of the environment.
struct Screen {
    wayland: Option<OsString>,
    bus: String,
}

/// The first half of the room: mounts of its own, in which main is read-only and the screen is not there.
/// All or nothing: it fails when any part cannot be had.
fn cover(gitdir: &Path, agent: &str, screen: &Screen) -> Result<(), String> {
    let checkout = checkout_of(gitdir);
    let file = main_ref(gitdir, checkout)?;
    let caches = own_caches();
    fs::create_dir_all(gitdir.join("hooks")).map_err(|why| format!("hooks: {why}"))?;
    let here = std::env::current_dir().map_err(|why| format!("the folder: {why}"))?;
    // Named after the namespace of whoever asks, so before this one gets its own.
    let runtime = set("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| format!("/run/user/{}", sys::uid()).into());
    let notes: Vec<PathBuf> = [&runtime, &caches].into_iter().filter(|folder| folder.is_dir()).map(|folder| walls_note(folder)).collect();
    for note in &notes {
        let _ = OpenOptions::new().append(true).create(true).open(note);
    }
    let compiled = caches.join("agent-harness-python");
    let _ = fs::create_dir_all(&compiled);
    unpack_stash(gitdir);
    let user = switches(gitdir);
    let git = pointers(gitdir, &slots(gitdir, &caches), agent, &here)?;
    own_user(libc::CLONE_NEWNS)?;
    mount(None, Path::new("/"), libc::MS_REC | libc::MS_PRIVATE, None)?;
    match checkout {
        Some(top) => {
            bind(top, true)?;
            for name in [".git".to_string()].into_iter().chain(setting(checkout, "direct")) {
                let path = top.join(name);
                if path.exists() {
                    bind(&path, false)?;
                }
            }
        }
        None => bind(gitdir, false)?,
    }
    // The folders down to main's file, or one could move a folder away and put another in its place.
    let above: Vec<&Path> = file.ancestors().skip(1).take_while(|folder| folder.as_os_str().len() > gitdir.as_os_str().len()).collect();
    for folder in above.iter().rev() {
        bind(folder, false)?;
    }
    // Also shut: what the one outside runs (this program and compiled code), and the notes that say walls can be made.
    let mut shut = vec![file.clone(), gitdir.join("HEAD"), gitdir.join("hooks"), gitdir.join("agent"), gitdir.join("config"), compiled];
    shut.extend(notes);
    // What else decides about main: the index that the user commits from, and what would make git read another commit for
    // one of main's.
    let _ = OpenOptions::new().append(true).create(true).open(gitdir.join("packed-refs"));
    let _ = fs::create_dir_all(gitdir.join("refs/replace"));
    shut.extend(["index", "packed-refs", "refs/replace"].map(|name| gitdir.join(name)));
    shut.extend(std::env::current_exe().ok());
    shut.extend(user);
    shut.extend(git.shut);
    // With the folders on the way, or one could be moved away and another put in its place, as with the cache, in which a
    // note could then say that there are no walls.
    hold(&shut)?;
    for folder in git.open.iter().filter(|folder| folder.is_dir()) {
        bind(folder, false)?;
    }
    for (top, file) in git.held.iter().filter(|(_, file)| file.exists()) {
        // Or one could move a folder away and put another in its place.
        let above: Vec<&Path> = file.ancestors().skip(1).take_while(|folder| folder.as_os_str().len() > top.as_os_str().len()).collect();
        above.iter().rev().try_for_each(|folder| pin(folder))?;
        bind(file, true)?;
    }
    hide_screen(&runtime, screen)?;
    // Or it still stands in the folder under the mount, which can be written.
    std::env::set_current_dir(here).map_err(|why| format!("the folder: {why}"))
}

/// The screen, the buses and whatever else runs a program outside for whoever connects. Not Docker and Podman, which
/// projects need: a known limit.
fn hide_screen(runtime: &Path, screen: &Screen) -> Result<(), String> {
    let mut sockets: HashSet<PathBuf> = screen.wayland.iter().map(|name| runtime.join(name)).collect();
    sockets.extend(screen.bus.split("unix:path=").skip(1).map(|each| PathBuf::from(each.split([',', ';']).next().unwrap_or_default())));
    let mut folders = vec![PathBuf::from("/tmp/.X11-unix"), format!("/tmp/tmux-{}", sys::uid()).into()];
    for runtime in [runtime.to_path_buf(), format!("/run/user/{}", sys::uid()).into()] {
        for entry in fs::read_dir(&runtime).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let named = |start: &str| name.as_bytes().starts_with(start.as_bytes());
            if named("wayland-") || name == "bus" || named("sway-ipc") || named("niri") || named("nvim") {
                sockets.insert(entry.path());
            }
        }
        folders.extend(["systemd", "at-spi", "hypr", "emacs"].map(|name| runtime.join(name)));
    }
    for path in sockets {
        if fs::metadata(&path).is_ok_and(|found| found.file_type().is_socket()) {
            // It may have gone meanwhile.
            let _ = mount(Some(Path::new("/dev/null")), &path, libc::MS_BIND, None);
        }
    }
    let tmpfs = CString::new("tmpfs").unwrap_or_default();
    folders.sort();
    folders.dedup();
    for folder in folders.iter().filter(|folder| folder.is_dir()) {
        mount(Some(Path::new("none")), folder, libc::MS_RDONLY, Some(&tmpfs))?;
    }
    Ok(())
}

/// The second half: below the namespace that mounted, so nothing can be taken off again. Sockets without a file, which
/// the X server has too, are cut off by Landlock: the room cannot reach those made outside it.
fn seal() -> Result<(), String> {
    own_user(0)?;
    sure(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } as _, "no_new_privs")?;
    if landlock() < 6 {
        return Err("the kernel is too old: Landlock of Linux 6.12 or newer is needed".into());
    }
    let rules: [u64; 3] = [0, 0, 1];
    let set = sure(unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, rules.as_ptr(), std::mem::size_of_val(&rules), 0) }, "Landlock")?;
    sure(unsafe { libc::syscall(libc::SYS_landlock_restrict_self, set, 0) }, "Landlock").map(drop)
}

/// Where the room can be made, nothing runs outside it.
fn or_refuse(done: Result<(), String>) {
    if let Err(why) = done {
        eprintln!("Not run: this project's commands run only in a closed room, and it cannot be made here ({why}). Tell the user.");
        unsafe { libc::_exit(126) };
    }
}

/// Also without walls, no window opens by itself.
fn no_screen() -> Screen {
    let screen = Screen { wayland: set("WAYLAND_DISPLAY"), bus: std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default() };
    for name in ["DISPLAY", "WAYLAND_DISPLAY", "AGENT_ROOM"] {
        std::env::remove_var(name);
    }
    screen
}

// ---------------------------------------------------------------- processes

fn below(pid: i32, found: &mut Vec<i32>) {
    for thread in fs::read_dir(format!("/proc/{pid}/task")).into_iter().flatten().flatten() {
        for child in text(thread.path().join("children")).split_whitespace().filter_map(|each| each.parse().ok()) {
            found.push(child);
            below(child, found);
        }
    }
}

pub fn all_below(pid: i32) -> Vec<i32> {
    let mut found = Vec::new();
    below(pid, &mut found);
    found
}

fn signal(pid: i32, number: libc::c_int) {
    unsafe { libc::kill(pid, number) };
}

fn kill_below(pid: i32) {
    let mut stopped = HashSet::new();
    loop {
        // Stopped first, so that none starts another meanwhile.
        let found: Vec<i32> = all_below(pid).into_iter().filter(|each| !stopped.contains(each)).collect();
        if found.is_empty() {
            break;
        }
        found.iter().for_each(|&each| signal(each, libc::SIGSTOP));
        stopped.extend(found);
    }
    stopped.iter().for_each(|&each| signal(each, libc::SIGKILL));
}

/// What `/proc/PID/stat` says after the name, from the state on.
fn stat(pid: i32) -> Vec<String> {
    let said = text(format!("/proc/{pid}/stat"));
    said.rsplit_once(')').map(|(_, rest)| rest.split_whitespace().map(str::to_string).collect()).unwrap_or_default()
}

fn words_of(file: impl AsRef<Path>) -> Vec<Vec<u8>> {
    let mut found: Vec<Vec<u8>> = fs::read(file).unwrap_or_default().split(|&c| c == 0).map(<[u8]>::to_vec).collect();
    found.pop();
    found
}

fn path_of(word: &[u8]) -> PathBuf {
    PathBuf::from(OsStr::from_bytes(word))
}

// ---------------------------------------------------------------- the whole check

/// The commands that a check is made of, each as words. What the shell does by itself is never seen as a process.
fn parts(command: &str) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    for part in command.replace("&&", "\n").replace("||", "\n").split([';', '|', '\n', '(', ')']) {
        let Some(mut words) = shell_words(part) else { continue };
        let assigns = |word: &String| word.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_'));
        let skip = words.iter().take_while(|word| assigns(word)).count();
        words.drain(..skip);
        if words.first().is_some_and(|word| !["cd", "export", "set", "true", "false", ":", "test", "[", "echo"].contains(&word.as_str())) {
            found.push(words);
        }
    }
    found
}

/// Words as a shell reads quotes and backslashes, or nothing where a quote is left open.
fn shell_words(line: &str) -> Option<Vec<String>> {
    let mut found = Vec::new();
    let mut word: Option<String> = None;
    let mut letters = line.chars();
    while let Some(c) = letters.next() {
        match c {
            ' ' | '\t' | '\r' | '\n' => found.extend(word.take()),
            '\'' => loop {
                match letters.next()? {
                    '\'' => break,
                    c => word.get_or_insert_default().push(c),
                }
            },
            '"' => {
                word.get_or_insert_default();
                loop {
                    match letters.next()? {
                        '"' => break,
                        '\\' => {
                            let next = letters.next()?;
                            if !['"', '\\'].contains(&next) {
                                word.get_or_insert_default().push('\\');
                            }
                            word.get_or_insert_default().push(next);
                        }
                        c => word.get_or_insert_default().push(c),
                    }
                }
            }
            '\\' => word.get_or_insert_default().push(letters.next()?),
            c => word.get_or_insert_default().push(c),
        }
    }
    found.extend(word);
    Some(found)
}

/// A command without the interpreters in front of it, and each file of the project named from its top.
pub fn plain(words: &[String], at: &Path, tops: &[&Path]) -> Vec<String> {
    let base = |word: &str| word.rsplit('/').next().unwrap_or_default().to_string();
    let interpreter = |word: &str| {
        let name = base(word);
        ["sh", "bash", "dash", "zsh", "fish", "node", "ruby", "perl", "env", "nice", "time", "timeout", "stdbuf", "setsid", "nohup"].contains(&name.as_str())
            || name.strip_prefix("python").is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit() || c == '.'))
    };
    let option = |word: &str| {
        let number = word.strip_suffix(['s', 'm', 'h', 'd']).unwrap_or(word);
        let assigns = word.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_'));
        word.starts_with('-') || assigns || !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit())
    };
    let mut first = 0;
    while first + 1 < words.len() && interpreter(&words[first]) {
        first += 1;
        while first + 1 < words.len() && option(&words[first]) {
            first += 1;
        }
    }
    let name = |(number, word): (usize, &String)| {
        let path = real(&at.join(word));
        let inside = tops.iter().find_map(|top| path.strip_prefix(top).ok().filter(|rest| !rest.as_os_str().is_empty() && path.is_file()));
        match inside {
            Some(rest) => rest.to_string_lossy().into_owned(),
            None if number > 0 => word.clone(),
            None => base(word),
        }
    };
    words.iter().skip(first).enumerate().map(name).collect()
}

/// A string at the top of a TOML file, in any of its four forms.
fn toml_string(said: &str, key: &str) -> Option<String> {
    let mut rest = said;
    while !rest.is_empty() {
        let line = rest.split('\n').next().unwrap_or_default();
        if line.trim_start().starts_with('[') {
            break;
        }
        let value = line.split_once('=').filter(|(name, _)| name.trim().trim_matches(['"', '\'']) == key);
        let Some((name, _)) = value else {
            // Over a string of many lines, so that nothing in it is taken for a key.
            let open = line.split_once('=').map(|(_, value)| value.trim_start()).and_then(|value| ["\"\"\"", "'''"].into_iter().find(|mark| value.starts_with(mark)));
            let skip = open.and_then(|mark| {
                let from = rest.find(mark)? + 3;
                Some(from + rest[from..].find(mark)? + 3)
            });
            rest = &rest[skip.unwrap_or_else(|| (line.len() + 1).min(rest.len()))..];
            continue;
        };
        let value = rest[name.len() + 1..].trim_start_matches([' ', '\t']);
        let (mark, escapes) = [("\"\"\"", true), ("'''", false), ("\"", true), ("'", false)].into_iter().find(|(mark, _)| value.starts_with(mark))?;
        let mut body = &value[mark.len()..];
        if mark.len() == 3 {
            body = body.strip_prefix('\n').unwrap_or(body);
        }
        let mut out = String::new();
        let mut letters = body.char_indices();
        while let Some((at, c)) = letters.next() {
            if body[at..].starts_with(mark) {
                return Some(out);
            }
            if c != '\\' || !escapes {
                out.push(c);
                continue;
            }
            match letters.next()?.1 {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                // At the end of a line: the break and what is blank after it go.
                '\n' => {
                    while letters.clone().next().is_some_and(|(_, c)| c.is_whitespace()) {
                        letters.next();
                    }
                }
                c => out.push(c),
            }
        }
        return None;
    }
    None
}

/// What one look at a room's processes knows.
pub struct Watched {
    /// The process that made the room.
    pub pid: i32,
    slots: PathBuf,
    checkout: PathBuf,
    gitdir: PathBuf,
    /// Whether a subagent made the room: then the checkout counts like a copy.
    agent: bool,
    seen: HashSet<(usize, usize)>,
    /// When to look next.
    pub at: Instant,
}

impl Watched {
    pub fn new(pid: i32, gitdir: &Path, slots: PathBuf) -> Watched {
        let checkout = gitdir.parent().unwrap_or(gitdir).to_path_buf();
        let agent = words_of(format!("/proc/{pid}/cmdline")).get(4).is_some_and(|agent| !agent.is_empty());
        Watched { pid, slots, checkout, gitdir: gitdir.to_path_buf(), agent, seen: HashSet::new(), at: Instant::now() + FIRST_LOOK }
    }

    /// The project's whole check or daily command, when a process of the room in a worker's copy runs it: the builder
    /// runs it once for all that waits. In the same pass, what costs too much, there or in a subagent's checkout.
    fn whole_check(&mut self) -> Option<String> {
        let settings = text(self.checkout.join(".agent.toml"));
        let mut wasted = None;
        for pid in all_below(self.pid) {
            let Ok(at) = fs::read_link(format!("/proc/{pid}/cwd")) else { continue };
            let number = at.strip_prefix(&self.slots).ok().and_then(|rest| rest.components().next()).map(|first| first.as_os_str().to_string_lossy().into_owned());
            let number = number.filter(|number| !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit()));
            let copy = number.is_some();
            let top = match number {
                Some(number) => self.slots.join(number),
                None if self.agent && at.starts_with(&self.checkout) => self.checkout.clone(),
                None => continue,
            };
            let words: Vec<String> = words_of(format!("/proc/{pid}/cmdline")).iter().map(|word| String::from_utf8_lossy(word).into_owned()).collect();
            if words.is_empty() {
                continue;
            }
            let ran = plain(&words, &at, &[&top, &self.checkout]);
            if wasted.is_none() {
                wasted = waste::sentence(&ran, &at, &top, &self.gitdir, true);
            }
            if !copy {
                continue;
            }
            for (which, name) in ["check", "daily"].into_iter().enumerate() {
                let said = toml_string(&settings, name).unwrap_or_default();
                let (whole, files) = said.split_once("{files}").map_or((said.as_str(), false), |(whole, _)| (whole, true));
                let wanted = parts(whole);
                for (index, part) in wanted.iter().enumerate() {
                    let part = plain(part, &top, &[&top]);
                    if ran == part || (files || name == "daily") && ran.starts_with(&part) {
                        self.seen.insert((which, index));
                    }
                }
                if !wanted.is_empty() && (0..wanted.len()).all(|index| self.seen.contains(&(which, index))) {
                    return Some(format!(
                        "`{}` is the whole check. The builder runs it once for all work that waits, so never run it yourself. Try only what you changed: one test, one crate, one page. \
                         You want its list of what is slow or wrong? The last ones are in .git/agent/logs/check-*.log of the main checkout. Your task is the check itself? Then make it your proof: agent task proof ID \"COMMAND\"",
                        whole.trim()
                    ));
                }
            }
        }
        wasted
    }

    /// The daemon's look. What it finds, the room is told why and then ended: killed from here, so that a command that
    /// stops the room's own process holds nothing up.
    pub fn look(&mut self, mut to: &UnixStream) -> bool {
        self.at = Instant::now() + LOOK;
        let Some(why) = self.whole_check() else { return false };
        let _ = to.write_all(why.as_bytes());
        kill_below(self.pid);
        signal(self.pid, libc::SIGCONT);
        true
    }
}

// ---------------------------------------------------------------- who asks

const NS_GET_PARENT: libc::c_ulong = 0xb702;

fn namespace(pid: &str) -> Option<u64> {
    fs::metadata(format!("/proc/{pid}/ns/user")).ok().map(|found| found.ino())
}

/// The process that made a room with walls, seen from outside: its user namespace is a direct child of this one's.
/// Nothing inside a room can make such a namespace, as all there is two levels down.
pub fn made_a_room(pid: i32) -> bool {
    let Ok(space) = File::open(format!("/proc/{pid}/ns/user")) else { return false };
    let parent = unsafe { libc::ioctl(space.as_raw_fd(), NS_GET_PARENT as _) };
    if parent < 0 {
        return false;
    }
    let parent = unsafe { File::from_raw_fd(parent) };
    let held = |of: &str| {
        let said = text(format!("/proc/{of}/status"));
        said.lines().filter(|line| line.starts_with("NoNewPrivs:") || line.starts_with("Seccomp")).map(str::to_string).collect::<Vec<_>>()
    };
    let words = words_of(format!("/proc/{pid}/cmdline"));
    parent.metadata().ok().map(|found| found.ino()) == namespace("self")
        && held(&pid.to_string()) == held("self")
        && words.get(1).is_some_and(|word| word == b"room")
        && words.get(2).is_some_and(|word| word == b"run")
}

/// The room that this process is in: its outermost ancestor that registered, or that visibly made one. Never by what
/// the process says itself.
pub fn room_of(peer: i32, registered: &[i32]) -> Option<i32> {
    let (mut pid, mut found) = (peer, None);
    while pid > 1 {
        if pid != peer && (registered.contains(&pid) || made_a_room(pid)) {
            found = Some(pid);
        }
        pid = stat(pid).get(1).and_then(|parent| parent.parse().ok()).unwrap_or(0);
    }
    found
}

/// Whether this process is somewhere below the daemon's own: in a room or another sandbox.
pub fn apart(peer: i32) -> bool {
    namespace(&peer.to_string()) != namespace("self")
}

/// Whether this process started this one. Nothing left over from a room of an app gets below the daemon.
pub fn below_this(mut pid: i32) -> bool {
    let own = std::process::id() as i32;
    while pid > 1 && pid != own {
        pid = stat(pid).get(1).and_then(|parent| parent.parse().ok()).unwrap_or(0);
    }
    pid == own
}

/// What the daemon keeps of a room that asks to be watched, read from the process itself.
pub fn registered(pid: i32, args: &[Vec<u8>]) -> Option<Watched> {
    let [_, _, gitdir, slots] = args else { return None };
    Some(Watched::new(pid, &path_of(gitdir), path_of(slots)))
}

/// The environment of an `agent task` from a room: that of the process that made the room, with its agent. Nobody
/// becomes another by setting a variable.
pub fn outside_env(room: i32) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = words_of(format!("/proc/{room}/environ"))
        .into_iter()
        .filter_map(|pair| {
            let at = pair.iter().skip(1).position(|&c| c == b'=')? + 1;
            Some((OsString::from_vec(pair[..at].to_vec()), OsString::from_vec(pair[at + 1..].to_vec())))
        })
        .filter(|(name, _)| !name.as_bytes().starts_with(b"AGENT_ID") && !name.as_bytes().starts_with(b"AGENT_ROOM"))
        .collect();
    env.push(("AGENT_DOOR".into(), "1".into()));
    env.push(("AGENT_ROOM_PID".into(), room.to_string().into()));
    if let Some(agent) = words_of(format!("/proc/{room}/cmdline")).get(4).filter(|agent| !agent.is_empty()) {
        env.push(("AGENT_ID".into(), OsString::from_vec(agent.clone())));
    }
    env
}

/// The git folder that git would find from here, without running it on what a room wrote.
fn git_common(folder: &Path) -> Option<PathBuf> {
    for at in folder.ancestors() {
        let dot = at.join(".git");
        let gitdir = if dot.is_dir() {
            dot
        } else if dot.is_file() {
            at.join(text(&dot).trim().strip_prefix("gitdir: ")?)
        } else {
            continue;
        };
        let common = text(gitdir.join("commondir"));
        return fs::canonicalize(if common.is_empty() { gitdir.clone() } else { gitdir.join(common.trim()) }).ok();
    }
    None
}

/// In a process forked for it, outside: one `agent task` of a room. It takes the caller's place (files and folder) with
/// the room's environment, and answers. For another project than the room's the caller runs it itself.
pub fn serve_task(stream: &UnixStream, room: i32, args: &[Vec<u8>], files: &[File]) -> ! {
    unsafe {
        libc::setpgid(0, 0);
        for number in [libc::SIGCHLD, libc::SIGTERM, libc::SIGPIPE, libc::SIGINT, libc::SIGHUP] {
            libc::signal(number, libc::SIG_DFL);
        }
        mask(libc::SIG_UNBLOCK);
    }
    let _ = stream.set_nonblocking(false);
    let gitdir = words_of(format!("/proc/{room}/cmdline")).get(3).map(|word| path_of(word)).unwrap_or_default();
    let env = outside_env(room);
    let env_of = |wanted: &str| env.iter().find(|(name, value)| name == wanted && !value.is_empty()).map(|(_, value)| value.clone());
    // Only the path counts: the open folder itself is the room's view of it.
    let folder = files.get(3).and_then(|here| fs::read_link(format!("/proc/self/fd/{}", here.as_raw_fd())).ok()).map(|path| real(&path)).unwrap_or_default();
    let tops = [checkout_of(&gitdir).unwrap_or(&gitdir).to_path_buf(), slots(&gitdir, &caches(env_of("XDG_CACHE_HOME"), env_of("HOME")))];
    let ours = tops.iter().any(|top| folder.starts_with(top)) && git_common(&folder).as_deref() == Some(gitdir.as_path());
    if files.len() < 4 || !ours {
        daemon::yourself(stream);
        unsafe { libc::_exit(0) };
    }
    for (to, file) in files[..3].iter().enumerate() {
        unsafe { libc::dup2(file.as_raw_fd(), to as i32) };
    }
    if std::env::set_current_dir(&folder).is_err() {
        unsafe { libc::_exit(1) };
    }
    for (name, _) in std::env::vars_os().collect::<Vec<_>>() {
        std::env::remove_var(name);
    }
    for (name, value) in env {
        std::env::set_var(name, value);
    }
    std::env::set_var("PWD", &folder);
    // In a process of its own: what runs there may replace itself with another program, and the answer is still due.
    let child = unsafe { libc::fork() };
    if child == 0 {
        // Here, and not by way of the daemon: whoever serves this has chosen where it runs, and without walls a daemon may
        // stand outside what shuts the caller in.
        std::process::exit(crate::task::run(args, std::process::id() as i32));
    }
    let mut status = 0;
    let waited = sys::again(|| unsafe { libc::waitpid(child, &mut status, 0) as isize });
    let code = if child < 0 || waited.is_err() { 1 } else { exit_code(status) };
    daemon::answer(stream, &Default::default(), code);
    unsafe { libc::_exit(0) }
}

/// `agent task` in a room: hand it to the one outside. Nothing when it is to run here after all.
pub fn door(args: &[Vec<u8>]) -> Option<i32> {
    let room = set("AGENT_ROOM")?;
    let paths = set("AGENT_ROOM_PATHS").unwrap_or_default();
    let here = std::env::current_dir().ok()?;
    if !paths.as_bytes().split(|&c| c == b':').any(|top| !top.is_empty() && here.starts_with(path_of(top))) {
        return None;
    }
    let stream = match room == "daemon" {
        true => client::folder().and_then(|folder| client::connect(&folder)),
        false => UnixStream::connect(room).ok(),
    };
    match stream.map_or(Said::Gone, |stream| client::ask(&stream, args)) {
        Said::Done(code) => Some(code),
        Said::Yourself => None,
        Said::Gone => {
            eprintln!("{GONE}");
            Some(1)
        }
    }
}

pub const GONE: &str = "agent task: the command that could run this has ended. Run it as a command of its own.";

// ---------------------------------------------------------------- one command

fn exit_code(status: libc::c_int) -> i32 {
    if libc::WIFSIGNALED(status) {
        128 + libc::WTERMSIG(status)
    } else {
        libc::WEXITSTATUS(status)
    }
}

const HEARD: [libc::c_int; 4] = [libc::SIGCHLD, libc::SIGTERM, libc::SIGHUP, libc::SIGINT];

fn mask(how: libc::c_int) -> libc::sigset_t {
    unsafe {
        let mut signals: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut signals);
        for number in HEARD {
            libc::sigaddset(&mut signals, number);
        }
        libc::sigprocmask(how, &signals, std::ptr::null_mut());
        signals
    }
}

static STOPPED: AtomicBool = AtomicBool::new(false);

extern "C" fn stop(_: libc::c_int) {
    STOPPED.store(true, Ordering::Relaxed);
}

/// What `run` was asked for.
struct Asked<'a> {
    gitdir: &'a Path,
    agent: &'a str,
    command: &'a [u8],
    shell: (OsString, OsString),
}

/// The shell that wrote the command, when it is one that can run it here, and its `$0`.
fn shell() -> (OsString, OsString) {
    let parent = unsafe { libc::getppid() };
    if let Ok(found) = fs::read_link(format!("/proc/{parent}/exe")) {
        if found.file_name().is_some_and(|name| name == "bash" || name == "zsh") {
            let called = words_of(format!("/proc/{parent}/cmdline")).into_iter().next().filter(|word| !word.is_empty()).map(OsString::from_vec);
            return (found.clone().into(), called.unwrap_or_else(|| found.into()));
        }
    }
    ("bash".into(), "bash".into())
}

/// The process between `run` and the shell. It dies with `run`, and all below it with itself.
fn keep(asked: &Asked, outside: i32, walls: bool, covered: bool, screen: &Screen, door: &OsStr) -> ! {
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = stop as *const () as usize;
        libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut());
        libc::signal(libc::SIGINT, libc::SIG_DFL);
        libc::signal(libc::SIGHUP, libc::SIG_DFL);
        libc::signal(libc::SIGXFSZ, libc::SIG_DFL);
        // What loses its parent stays below this one.
        libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
    }
    if walls {
        if !covered {
            or_refuse(cover(asked.gitdir, asked.agent, screen));
        }
        or_refuse(seal());
    }
    // Told only now, as a new user namespace forgets it.
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM, 0, 0, 0) };
    if unsafe { libc::getppid() } != outside {
        unsafe { libc::_exit(128) };
    }
    mask(libc::SIG_UNBLOCK);
    let checkout = asked.gitdir.parent().unwrap_or(asked.gitdir);
    let mut paths = checkout.as_os_str().to_os_string();
    paths.push(":");
    paths.push(own_caches().join("agent-harness"));
    std::env::set_var("AGENT_ROOM", door);
    std::env::set_var("AGENT_ROOM_PATHS", paths);
    // The names that the app's shell has (file 3), then the command, then the folder where it ended. That goes through a
    // pipe of this process, so that nothing the command leaves running holds the app's end of it (file 4).
    let script = "[ -n \"$BASH_VERSION\" ] && shopt -s expand_aliases; . /dev/fd/3 2>/dev/null; exec 3<&-; eval \"set --; $1\" 4>&-\n\
                  __code=$?; printf '%s\\n' \"$PWD\" >&4; exit $__code";
    let Ok((mut ended_in, says)) = io::pipe() else {
        eprintln!("agent: no pipe for the room");
        unsafe { libc::_exit(127) };
    };
    let (shell, called) = asked.shell.clone();
    let mut command = Command::new(&shell);
    command.arg0(called).arg("-c").arg(script).arg(&shell).arg(OsStr::from_bytes(asked.command));
    let to = says.as_raw_fd();
    unsafe { command.pre_exec(move || sys::check(libc::dup2(to, 4)).map(drop)) };
    let child = command.spawn();
    drop(says);
    let child = match child {
        Ok(child) => child.id() as i32,
        Err(why) => {
            eprintln!("agent: {}: {why}", shell.to_string_lossy());
            unsafe { libc::_exit(127) };
        }
    };
    loop {
        if STOPPED.load(Ordering::Relaxed) {
            kill_below(std::process::id() as i32);
            unsafe { libc::_exit(128 + libc::SIGTERM) };
        }
        let mut status = 0;
        let ended = unsafe { libc::waitpid(-1, &mut status, 0) };
        if ended == child {
            let mut folder = [0; 1 << 16];
            unsafe {
                libc::fcntl(ended_in.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK);
                libc::signal(libc::SIGPIPE, libc::SIG_IGN);
            }
            if let Ok(size) = ended_in.read(&mut folder) {
                unsafe { libc::write(4, folder.as_ptr().cast(), size) };
            }
            unsafe { libc::_exit(exit_code(status)) };
        }
    }
}

/// One `agent task` that `run` serves itself, where there is no daemon.
struct Served {
    child: i32,
    conn: Option<UnixStream>,
}

/// The process that the app started, for as long as the command runs.
struct Room {
    pid: i32,
    keeper: i32,
    /// Where `agent task pause` finds this room.
    logs: Option<File>,
    note: CString,
    paused: PathBuf,
    /// Its own look, while no daemon looks for it.
    watched: Watched,
    own_watch: bool,
    daemon: Option<UnixStream>,
    /// Whether this process is in the room itself: then all below it belongs to the room.
    inside: bool,
    door: Option<(UnixListener, PathBuf)>,
    served: Vec<Served>,
}

/// Tells the daemon to watch this process's room.
fn register(watched: &Watched, gitdir: &Path, stream: UnixStream) -> Option<UnixStream> {
    let args = [b"room".to_vec(), b"watch".to_vec(), gitdir.as_os_str().as_bytes().to_vec(), watched.slots.as_os_str().as_bytes().to_vec()];
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    client::tell(&stream, &args).ok()?;
    let mut said = [0];
    ((&stream).read(&mut said).ok()? == 1 && said == *b"R").then_some(())?;
    stream.set_read_timeout(None).ok()?;
    Some(stream)
}

impl Room {
    fn clean(&mut self) {
        if let Some(logs) = &self.logs {
            unsafe { libc::unlinkat(logs.as_raw_fd(), self.note.as_ptr(), 0) };
        }
        if let Some((_, path)) = self.door.take() {
            let _ = fs::remove_file(&path);
            let _ = path.parent().map(fs::remove_dir);
        }
    }

    /// Stops all. `agent task` cleans up behind itself, so it is only asked to stop. What is in the room is killed.
    fn end(&mut self, why: &str, code: i32) -> ! {
        self.served.iter().for_each(|each| signal(-each.child, libc::SIGTERM));
        match self.inside {
            true => kill_below(self.pid),
            false => {
                kill_below(self.keeper);
                signal(self.keeper, libc::SIGKILL);
            }
        }
        // They get ten seconds, then this goes on without them.
        let until = Instant::now() + Duration::from_secs(10);
        while self.served.iter().any(|each| unsafe { libc::waitpid(each.child, std::ptr::null_mut(), libc::WNOHANG) } == 0) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        if !why.is_empty() {
            eprintln!("{why}");
        }
        self.clean();
        std::process::exit(code);
    }

    /// What the daemon said of this room. Its end alone means that it is gone: then this process looks itself.
    fn hear_daemon(&mut self) {
        let Some(mut daemon) = self.daemon.as_ref() else { return };
        let mut why = Vec::new();
        let _ = daemon.set_nonblocking(true);
        let ended = daemon.read_to_end(&mut why);
        if !why.is_empty() {
            let why = String::from_utf8_lossy(&why).into_owned();
            self.end(&why, 2);
        }
        if ended.is_ok() || ended.is_err_and(|error| error.kind() != io::ErrorKind::WouldBlock) {
            self.daemon = None;
            self.own_watch = true;
            self.watched.at = Instant::now() + LOOK;
        }
    }

    fn look(&mut self, gitdir: &Path) {
        self.watched.at = Instant::now() + LOOK;
        if let Some(why) = self.watched.whole_check() {
            self.end(&why, 2);
        }
        // A new daemon may be there by now: started by whoever asked next, as nothing born in a room is one.
        if self.door.is_none() {
            let again = client::folder().and_then(|folder| client::connect(&folder));
            self.daemon = again.and_then(|stream| register(&self.watched, gitdir, stream));
            self.own_watch = self.daemon.is_none();
        }
    }

    fn accept(&mut self) {
        let Some((listener, _)) = &self.door else { return };
        let Ok((stream, _)) = listener.accept() else { return };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let Some((args, files)) = daemon::read_request(&stream) else { return };
        let asker = sys::peer(&stream).map_or(0, |(pid, _)| pid);
        if !all_below(self.keeper).contains(&asker) || args.first().is_none_or(|word| word != b"task") {
            daemon::yourself(&stream);
            return;
        }
        match unsafe { libc::fork() } {
            0 => serve_task(&stream, self.pid, &args, &files),
            child if child > 0 => {
                unsafe { libc::setpgid(child, child) };
                self.served.push(Served { child, conn: Some(stream) });
            }
            _ => {}
        }
    }

    /// Waits for the command to end, and returns its exit code.
    fn wait(&mut self, signals: &File, gitdir: &Path) -> i32 {
        loop {
            let listener = self.door.as_ref().map_or(-1, |(listener, _)| listener.as_raw_fd());
            let daemon = self.daemon.as_ref().map_or(-1, |stream| stream.as_raw_fd());
            let asking = self.served.iter().map(|each| each.conn.as_ref().map_or(-1, |conn| conn.as_raw_fd()));
            let fds: Vec<RawFd> = [signals.as_raw_fd(), daemon, listener].into_iter().chain(asking).collect();
            let mut waits: Vec<libc::pollfd> = fds.into_iter().map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
            let left = if self.own_watch { self.watched.at.saturating_duration_since(Instant::now()).as_millis() as i32 + 1 } else { -1 };
            unsafe { libc::poll(waits.as_mut_ptr(), waits.len() as _, left) };
            // It says nothing more: it has gone, so what it asked for stops too.
            for (each, wait) in self.served.iter_mut().zip(&waits[3..]) {
                if wait.revents != 0 {
                    signal(-each.child, libc::SIGTERM);
                    each.conn = None;
                }
            }
            if waits[1].revents != 0 {
                self.hear_daemon();
            }
            if waits[2].revents != 0 {
                self.accept();
            }
            if waits[0].revents != 0 {
                let mut said = [0u8; std::mem::size_of::<libc::signalfd_siginfo>()];
                let mut file = signals;
                if file.read(&mut said).is_ok() && u32::from_ne_bytes([said[0], said[1], said[2], said[3]]) != libc::SIGCHLD as u32 {
                    let why = if self.paused.exists() { "agent task: paused. Your work is kept. End your turn." } else { "" };
                    self.end(why, 128 + libc::SIGTERM);
                }
                loop {
                    let mut status = 0;
                    let ended = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
                    if ended <= 0 {
                        break;
                    }
                    self.served.retain(|each| each.child != ended);
                    if ended == self.keeper {
                        // The daemon says why before it kills, so that is read first.
                        self.hear_daemon();
                        // Killed from inside the room: what it ran must not go on unwatched.
                        if libc::WIFSIGNALED(status) && self.inside {
                            kill_below(self.pid);
                        }
                        self.clean();
                        return exit_code(status);
                    }
                }
            }
            if self.own_watch && Instant::now() >= self.watched.at {
                self.look(gitdir);
            }
        }
    }
}

/// A socket of this command's own, for where no daemon is.
fn own_door() -> Option<(UnixListener, PathBuf)> {
    for _ in 0..100 {
        let mut random = [0u8; 8];
        File::open("/dev/urandom").ok()?.read_exact(&mut random).ok()?;
        let folder = PathBuf::from(format!("/tmp/agent-room-{}-{:016x}", std::process::id(), u64::from_ne_bytes(random)));
        if fs::DirBuilder::new().mode(0o700).create(&folder).is_ok() {
            let path = folder.join("door");
            return Some((UnixListener::bind(&path).ok()?, path));
        }
    }
    None
}

fn run(args: &[Vec<u8>]) -> i32 {
    let [gitdir, agent, command] = args else {
        eprintln!("usage: agent room run GITDIR AGENT COMMAND");
        return 2;
    };
    let gitdir = &path_of(gitdir);
    // Files 3 and 4 are the guard's. Where there are none, nothing opened from here on may get one of these numbers.
    for fd in 3..5 {
        if unsafe { libc::fcntl(fd, libc::F_GETFD) } < 0 {
            unsafe { libc::open(c"/dev/null".as_ptr(), libc::O_RDWR) };
        }
    }
    // Nothing that this process starts holds the app's end of file 4.
    unsafe { libc::fcntl(4, libc::F_SETFD, libc::FD_CLOEXEC) };
    let asked = Asked { gitdir, agent: &String::from_utf8_lossy(agent), command, shell: shell() };
    let blocked = mask(libc::SIG_BLOCK);
    let signals = unsafe { libc::signalfd(-1, &blocked, libc::SFD_CLOEXEC) };
    if signals < 0 {
        or_refuse(Err(failed("signalfd")));
    }
    let signals = unsafe { File::from_raw_fd(signals) };
    let walls = walls();
    let screen = no_screen();
    let pid = std::process::id() as i32;

    // Opened before the mounts are made: from in the room this folder cannot be written any more.
    let logs = gitdir.join("agent/logs");
    let _ = fs::create_dir_all(&logs);
    let logs = OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY).open(logs).ok();
    let note = CString::new(format!("room-{pid}")).unwrap_or_default();
    if let Some(folder) = &logs {
        let fd = unsafe { libc::openat(folder.as_raw_fd(), note.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC | libc::O_CLOEXEC, 0o644) };
        if fd >= 0 {
            let thread = std::env::var("T3CODE_THREAD_ID").unwrap_or_default();
            let agent = String::from_utf8_lossy(agent);
            let who = if agent.is_empty() { thread } else { format!("{thread}:{agent}") };
            let _ = writeln!(unsafe { File::from_raw_fd(fd) }, "{} {who}", stat(pid).get(19).map_or("", String::as_str));
        }
    }

    let slots = slots(gitdir, &own_caches());
    let watched = Watched::new(pid, gitdir, slots.clone());
    // Without walls the daemon may stand outside what shuts the caller in, so the room serves and watches its command itself.
    let daemon = walls.then(client::reach).flatten().and_then(|stream| register(&watched, gitdir, stream));
    let inside = daemon.is_some();
    let door = if inside { None } else { own_door() };
    let mut room = Room {
        pid,
        keeper: 0,
        logs,
        note,
        paused: slots.join("paused"),
        own_watch: !inside,
        watched,
        daemon,
        inside,
        door,
        served: Vec::new(),
    };
    if inside {
        unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) };
        if walls {
            or_refuse(cover(gitdir, asked.agent, &screen));
        }
    }
    let door = room.door.as_ref().map_or_else(|| OsString::from("daemon"), |(_, path)| path.into());
    room.keeper = unsafe { libc::fork() };
    if room.keeper == 0 {
        // Nothing that reaches outside stays open for the commands to take.
        room.logs = None;
        room.daemon = None;
        room.door = None;
        drop(signals);
        keep(&asked, pid, walls, inside, &screen, &door);
    }
    if room.keeper < 0 {
        or_refuse(Err(failed("fork")));
    }
    room.wait(&signals, gitdir)
}

/// A proof or a check: in the same room, without a door.
fn only(args: &[Vec<u8>]) -> i32 {
    let [gitdir, command] = args else {
        eprintln!("usage: agent room only GITDIR COMMAND");
        return 2;
    };
    let gitdir = path_of(gitdir);
    let walls = walls();
    let screen = no_screen();
    if walls {
        or_refuse(cover(&gitdir, "", &screen).and_then(|()| seal()));
    }
    // Or the tests of a project that uses the harness take these for theirs.
    for name in ["AGENT_ID", "AGENT_ROOM_PID", "AGENT_ROOM_PATHS"] {
        std::env::remove_var(name);
    }
    if std::env::var_os("AGENT_DOOR").is_some() {
        std::env::set_var("AGENT_DOOR", "check"); // No proof or check is the lead.
    }
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        libc::signal(libc::SIGXFSZ, libc::SIG_DFL);
    }
    let why = Command::new("/bin/sh").arg0("sh").arg("-c").arg(OsStr::from_bytes(command)).exec();
    eprintln!("agent: sh: {why}");
    127
}

pub fn main(args: &[Vec<u8>]) -> i32 {
    match args.first().map(Vec::as_slice) {
        Some(b"run") => run(&args[1..]),
        Some(b"only") => only(&args[1..]),
        // The old script asks again after `door` below said to run it here.
        Some(b"door") => 125,
        _ => {
            eprintln!("usage: agent room run|only ...");
            2
        }
    }
}
