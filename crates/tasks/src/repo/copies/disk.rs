//! One limit for all that the harness keeps on this computer, of all projects together, and what goes first when it is
//! reached. Only what can be made again goes: what git ignores in a copy of the harness's, and its own temporary folders.
//! What git tracks or would save, `kept-*`, what a task names and pictures stay. In doubt it stays.
//!
//! In this order, and only as far as needed: build folders in the scratch of ended tasks; old versions beside a newer one
//! of the same thing; cargo's `incremental` of copies that nobody holds; their whole build folders, the longest unused
//! first; in copies that are held but idle, `incremental` and a comparison build folder unused for a day. Leftovers of
//! ended tasks and dead processes go at each sweep.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Instant;

use agent_base::tmp;
use serde_json::{json, Map, Value};

use super::ignored;
use crate::repo::{Fields, Repo, now, read_config};
use crate::Caller;

/// The copies that the builder compiles in. All wait for what it does there, so what they keep is the last to go.
pub const WARM: [&str; 3] = ["together", "beside", "third"];
/// The most that is kept when no project says otherwise, or a quarter of what is free if that is more, and never more than a
/// tenth of the disk. One large project alone keeps 20 GB in each of its warm copies.
const MOST: u64 = 100_000_000_000;
/// The free space below which less is kept: a twentieth of the disk, at most this.
const RESERVE: u64 = 30_000_000_000;
const HOUR: f64 = 3600.0;
const DAY: f64 = 24.0 * HOUR;
const SMALL: u64 = 1_000_000;
const PICTURES: [&str; 9] = ["png", "jpg", "jpeg", "webp", "gif", "bmp", "mp4", "webm", "mov"];
const LOCKS: [&str; 3] = [".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"];

/// Where all that is kept is, as `Repo::look` names it.
fn cache(caller: &Caller) -> PathBuf {
    let cache = match caller.var_os("XDG_CACHE_HOME").filter(|folder| !folder.is_empty()) {
        Some(folder) => caller.folder.join(folder),
        None => caller.home().join(".cache"),
    };
    fs::canonicalize(&cache).unwrap_or(cache).join("agent-harness")
}

/// Size and free space of the disk, in bytes.
fn space(caller: &Caller, folder: &Path) -> (u64, u64) {
    // Only the build that the tests run has this.
    #[cfg(feature = "for-tests")]
    if let Some((all, free)) = caller.var("AGENT_TEST_DISK").split_once(',') {
        return (all.parse().unwrap_or(0), free.parse().unwrap_or(0));
    }
    let mut found: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(agent_base::sys::path(folder).as_ptr(), &mut found) } != 0 {
        return (u64::MAX, u64::MAX);
    }
    let block = found.f_frsize as u64;
    (found.f_blocks as u64 * block, found.f_bavail as u64 * block)
}

/// `set` is a project's own `cache_gb`. A nearly full disk lowers both.
fn limit(kept: u64, set: Option<i64>, disk: u64, free: u64) -> u64 {
    let most = set.map_or_else(|| MOST.max(free / 4).min(disk / 10), |gb| gb as u64 * 1_000_000_000);
    let reserve = RESERVE.min(disk / 20);
    if free < reserve {
        most.min(kept.saturating_sub(reserve - free))
    } else {
        most
    }
}

fn read_json(file: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

fn write_json(file: &Path, value: &Value) {
    let new = file.with_extension("new");
    if File::create(&new).and_then(|mut out| out.write_all(value.to_string().as_bytes())).is_ok() {
        let _ = fs::rename(new, file);
    }
}

/// The cheap look: whether a sweep is due. Then it starts one, apart and at the lowest priority.
pub fn look(caller: &Caller) {
    let cache = cache(caller);
    if !cache.is_dir() {
        return;
    }
    let state = read_json(&cache.join("disk.json")).unwrap_or_default();
    let number = |name: &str| state[name].as_u64().unwrap_or(0);
    let since = now() - state["at"].as_f64().unwrap_or(0.0);
    let (disk, free) = space(caller, &cache);
    // Every half hour; sooner when the disk has lost 2 GB or is nearly full, or the limit was not reached.
    let mut due = since >= HOUR / 2.0
        || since >= HOUR / 12.0 && free + 2_000_000_000 < number("free")
        || since >= 60.0 && free < RESERVE.min(disk / 20)
        || since >= HOUR / 6.0 && number("total") > number("limit");
    #[cfg(feature = "for-tests")]
    {
        due |= !caller.var("AGENT_TEST_EVERY").is_empty();
    }
    if !due {
        return;
    }
    // One at a time: a sweep that is at work is enough.
    if !File::create(cache.join("disk.lock")).is_ok_and(|lock| agent_base::sys::lock(&lock, false)) {
        return;
    }
    let mut command = caller.command(crate::group::program(caller));
    // Not in the caller's folder and room, or the copy it was called in would count as in use.
    command.arg("__disk").current_dir(&cache).env_remove("AGENT_ROOM").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    let _ = command.spawn();
}

/// `agent __disk`: one sweep.
pub fn run(caller: &Caller) -> i32 {
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 19);
        // The idle class: the disk is used when nobody else wants it.
        libc::syscall(libc::SYS_ioprio_set, 1, 0, 3 << 13);
    }
    let cache = cache(caller);
    let Ok(lock) = File::create(cache.join("disk.lock")) else { return 0 };
    if agent_base::sys::lock(&lock, true) {
        sweep(caller, &cache);
    }
    0
}

/// What the lead has to hear of it, once.
pub fn said(repo: &Repo) -> Option<String> {
    let file = repo.slots.join("disk-note");
    let said = fs::read_to_string(&file).ok()?;
    let _ = fs::remove_file(file);
    Some(said.trim().to_string())
}

/// A task has ended: its temporary files go with it. The folder stays, as a server it started may still write there.
pub fn task_ended(repo: &Repo, task: &Value) {
    let named = named(task);
    for folder in [kept_scratch(repo, task), tmp::of(&repo.slots, &task.text("slot"))] {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            delete(&entry.path(), &|file| is_named(&named, file));
        }
    }
}

/// Where the scratch files of a bundle are while no worker has it.
fn kept_scratch(repo: &Repo, task: &Value) -> PathBuf {
    tmp::of(&repo.slots, &format!("b{}", task.text("id")))
}

/// What is in one folder goes to the other. Not what the walls keep there for a command.
fn move_all(from: &Path, to: &Path) -> bool {
    let all: Vec<_> = fs::read_dir(from).into_iter().flatten().flatten().filter(|entry| !entry.file_name().as_encoded_bytes().starts_with(b".own-")).collect();
    !all.is_empty() && tmp::make(to) && all.iter().filter(|entry| fs::rename(entry.path(), to.join(entry.file_name())).is_ok()).count() > 0
}

/// The copy is given back, and the scratch files wait for the next worker of this bundle.
pub fn keep_scratch(repo: &Repo, task: &Value) {
    move_all(&tmp::of(&repo.slots, &task.text("slot")), &kept_scratch(repo, task));
}

/// What a worker takes apart becomes other bundles, and each of their workers finds these files too.
pub fn copy_scratch(repo: &Repo, task: &Value, to: &[i64]) {
    let from = if task["slot"].is_i64() { tmp::of(&repo.slots, &task.text("slot")) } else { kept_scratch(repo, task) };
    for id in to.iter().filter(|id| **id != task.id()) {
        copy_all(&from, &kept_scratch(repo, &json!({"id": id})));
    }
}

/// What is in one folder is in the other too. Not what the walls keep there, and what cannot be read is left out.
pub fn copy_all(from: &Path, to: &Path) {
    if !tmp::make(to) && !to.is_dir() && fs::create_dir(to).is_err() {
        return;
    }
    for entry in fs::read_dir(from).into_iter().flatten().flatten().filter(|entry| !entry.file_name().as_encoded_bytes().starts_with(b".own-")) {
        let (file, into) = (entry.path(), to.join(entry.file_name()));
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => copy_all(&file, &into),
            Ok(kind) if kind.is_symlink() => drop(fs::read_link(&file).and_then(|goal| std::os::unix::fs::symlink(goal, &into))),
            Ok(kind) if kind.is_file() => drop(fs::copy(&file, &into)),
            _ => {}
        }
    }
}

/// The next worker finds them in its own folder. Whether there are any.
pub fn give_scratch(repo: &Repo, task: &Value) -> bool {
    move_all(&kept_scratch(repo, task), &tmp::of(&repo.slots, &task.text("slot")))
}

/// Every word of the list that may name a file.
fn named(book: &Value) -> HashSet<String> {
    fn walk(value: &Value, found: &mut HashSet<String>) {
        match value {
            Value::String(text) => {
                let words = text.split(|c: char| c.is_whitespace() || ",;:()[]<>\"'`".contains(c));
                found.extend(words.map(|word| word.trim_end_matches(['.', '/'])).filter(|word| word.contains(['/', '.'])).map(String::from));
            }
            Value::Array(list) => list.iter().for_each(|each| walk(each, found)),
            // `ignored`, `made` and `left_out` only list what builds left, so nobody named those.
            Value::Object(map) => map.iter().filter(|(key, _)| !matches!(key.as_str(), "ignored" | "made" | "left_out")).for_each(|(_, each)| walk(each, found)),
            _ => {}
        }
    }
    let mut found = HashSet::new();
    walk(book, &mut found);
    found
}

/// By its name, its whole path or any end of it that has a folder. A folder that is named keeps only the files that are.
fn is_named(named: &HashSet<String>, file: &Path) -> bool {
    if named.is_empty() || file.is_dir() {
        return false;
    }
    let text = file.to_string_lossy();
    file.file_name().and_then(|name| name.to_str()).is_some_and(|name| named.contains(name)) || named.contains(text.as_ref()) || text.match_indices('/').any(|(at, _)| {
        let end = &text[at + 1..];
        end.contains('/') && named.contains(end)
    })
}

struct Project {
    slots: PathBuf,
    /// The harness's notes in the repository, where that is still there.
    notes: Option<PathBuf>,
    /// The copies of unfinished tasks. None: the list cannot be read, so each counts as held.
    held: Option<HashSet<String>>,
    /// The numbers of unfinished bundles.
    open: HashSet<i64>,
    named: HashSet<String>,
    set: Option<i64>,
}

impl Project {
    fn holds(&self, number: &str) -> bool {
        self.held.as_ref().is_none_or(|held| held.contains(number))
    }
}

/// The repository that a copy in this folder belongs to, from its `.git` file.
fn repository(slots: &Path) -> Option<PathBuf> {
    fs::read_dir(slots).ok()?.flatten().find_map(|entry| {
        let said = fs::read_to_string(entry.path().join(".git")).ok()?;
        let own = Path::new(said.trim().strip_prefix("gitdir: ")?);
        let common = own.parent()?.parent()?;
        common.join("agent").is_dir().then(|| common.to_path_buf())
    })
}

/// The project's own `cache_gb`. The 10 that `agent task` once wrote into each file was no choice of anybody's.
fn chosen(checkout: &Path) -> Option<i64> {
    let file = checkout.join(".agent.toml");
    let set = read_config(&file).ok()?.get("cache_gb")?.as_i64().filter(|&gb| gb >= 0)?;
    let old = fs::read_to_string(&file).is_ok_and(|said| said.contains("in each copy of the code"));
    (!(old && set == 10)).then_some(set)
}

fn project(slots: PathBuf) -> Project {
    let mut project = Project { slots, notes: None, held: Some(HashSet::new()), open: HashSet::new(), named: HashSet::new(), set: None };
    let Some(common) = repository(&project.slots) else { return project };
    project.set = common.parent().filter(|_| common.ends_with(".git")).and_then(chosen);
    let notes = common.join("agent");
    let file = notes.join("tasks.json");
    match read_json(&file) {
        Some(book) => {
            let tasks = book["tasks"].as_array().cloned().unwrap_or_default();
            let unfinished = tasks.iter().filter(|task| !matches!(task["state"].as_str(), Some("accepted" | "dropped")));
            project.open = unfinished.clone().filter_map(|task| task["id"].as_i64()).collect();
            project.held = Some(unfinished.filter_map(|task| task["slot"].as_i64().map(|slot| slot.to_string()).or_else(|| task["slot"].as_str().map(String::from))).collect());
            project.named = named(&book);
        }
        None if file.exists() => project.held = None,
        None => {}
    }
    project.notes = Some(notes);
    project
}

fn modified(file: &Path) -> i64 {
    fs::symlink_metadata(file).map_or(0, |about| about.mtime())
}

/// The names in a folder, with what is a folder of its own.
fn entries(folder: &Path) -> impl Iterator<Item = (String, PathBuf, bool)> {
    let found = fs::read_dir(folder).into_iter().flatten().flatten();
    found.map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path(), entry.file_type().is_ok_and(|kind| kind.is_dir())))
}

/// The last change anywhere in it.
fn newest(path: &Path) -> i64 {
    let own = modified(path);
    if !fs::symlink_metadata(path).is_ok_and(|about| about.is_dir()) {
        return own;
    }
    entries(path).map(|(_, each, _)| newest(&each)).fold(own, i64::max)
}

fn is_hash(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|c| c.is_ascii_hexdigit())
}

/// The name before cargo's hash, as in `serde-0123456789abcdef`.
fn hashed(text: &str) -> Option<&str> {
    text.rsplit_once('-').filter(|(_, hash)| is_hash(hash)).map(|(name, _)| name)
}

/// What a walk over all has found so far. The size of a version of cargo's is remembered, as it is written once.
struct Sizes {
    before: Map<String, Value>,
    after: Map<String, Value>,
    /// Files with more names than one, counted once.
    seen: HashSet<(u64, u64)>,
}

impl Sizes {
    /// What it takes on the disk. A link is not followed.
    fn of(&mut self, path: &Path) -> u64 {
        let Ok(about) = fs::symlink_metadata(path) else { return 0 };
        let own = about.blocks() * 512;
        if !about.is_dir() {
            return if about.nlink() > 1 && !self.seen.insert((about.dev(), about.ino())) { 0 } else { own };
        }
        if !path.file_name().and_then(|name| name.to_str()).is_some_and(is_hash) {
            return own + entries(path).map(|(_, each, _)| self.of(&each)).sum::<u64>();
        }
        let changed = entries(path).map(|(_, each, _)| modified(&each)).fold(about.mtime(), i64::max);
        let key = path.to_string_lossy().into_owned();
        let known = self.before.get(&key).filter(|known| known[0].as_i64() == Some(changed)).and_then(|known| known[1].as_u64());
        let size = known.unwrap_or_else(|| own + entries(path).map(|(_, each, _)| self.of(&each)).sum::<u64>());
        self.after.insert(key, json!([changed, size]));
        size
    }
}

/// Removes all that `keep` lets go. Returns what that freed: a file with another name elsewhere frees nothing.
fn delete(path: &Path, keep: &dyn Fn(&Path) -> bool) -> u64 {
    let Ok(about) = fs::symlink_metadata(path) else { return 0 };
    if keep(path) {
        return 0;
    }
    let own = about.blocks() * 512;
    if about.is_dir() {
        // What a killed room's overlay left, which not even its owner can list.
        if about.mode() & 0o700 != 0o700 && path.starts_with(tmp::folder()) {
            let _ = fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        }
        let inside: u64 = entries(path).map(|(_, each, _)| delete(&each, keep)).sum();
        inside + if fs::remove_dir(path).is_ok() { own } else { 0 }
    } else if fs::remove_file(path).is_ok() && about.nlink() == 1 {
        own
    } else {
        0
    }
}

/// Where commands run, and what runs. A copy with one of them is not touched.
struct Running {
    at: Vec<PathBuf>,
    looked: Instant,
}

impl Running {
    fn look(below: &[&Path]) -> Running {
        let mut at = Vec::new();
        let own = std::process::id().to_string();
        for (pid, process, _) in entries(Path::new("/proc")) {
            if pid == own || !pid.bytes().all(|c| c.is_ascii_digit()) {
                continue;
            }
            at.extend(fs::read_link(process.join("exe")).ok());
            let Ok(cwd) = fs::read_link(process.join("cwd")) else { continue };
            if !below.iter().any(|folder| cwd.starts_with(folder)) {
                continue;
            }
            // Also the app of a worker stands in its copy, idle: only a command in a room counts.
            let has = |file: &str, mark: &[u8]| fs::read(process.join(file)).is_ok_and(|said| said.split(|&c| c == 0).any(|word| word.starts_with(mark)));
            if has("environ", b"AGENT_ROOM=") || has("cmdline", b"room") {
                at.push(cwd);
            }
        }
        Running { at, looked: Instant::now() }
    }

    fn under(&self, folder: &Path) -> bool {
        self.at.iter().any(|each| each.starts_with(folder))
    }
}

/// A copy of the code, or the scratch folder of one.
struct Place {
    project: usize,
    path: PathBuf,
    /// Its number for a worker's copy, else its name.
    name: String,
    scratch: bool,
}

impl Place {
    fn folders(&self, projects: &[Project]) -> Vec<PathBuf> {
        let slots = &projects[self.project].slots;
        let number = self.name.bytes().all(|c| c.is_ascii_digit());
        if number {
            vec![slots.join(&self.name), slots.join(format!("scratch-{}", self.name))]
        } else {
            vec![self.path.clone()]
        }
    }

    /// The locks of the harness's to hold while something goes. None: someone is at work here.
    fn free(&self, projects: &[Project], running: &Running) -> Option<Vec<File>> {
        if self.folders(projects).iter().any(|folder| running.under(folder)) {
            return None;
        }
        let Some(notes) = &projects[self.project].notes else { return Some(Vec::new()) };
        let take = |name: String| {
            let file = OpenOptions::new().append(true).create(true).open(notes.join(format!("{name}.lock"))).ok()?;
            agent_base::sys::lock(&file, false).then_some(file)
        };
        let shared = match self.name.as_str() {
            "build" => "builder",
            "base" => "check-main",
            "daily" | "quick" => &self.name,
            warm if WARM.contains(&warm) => &self.name,
            // Only asked: held, a worker's `done` would be refused while this goes on.
            number => {
                take(format!("done-{number}"))?;
                take(format!("finish-{number}"))?;
                return Some(Vec::new());
            }
        };
        take(shared.to_string()).map(|lock| vec![lock])
    }
}

/// One thing that can go.
struct Unit {
    rank: u8,
    age: i64,
    place: usize,
    paths: Vec<PathBuf>,
    /// The build folders of cargo whose locks must be free.
    profiles: Vec<PathBuf>,
    /// Cargo's own, which goes as a whole. Else pictures in it stay.
    plain: bool,
}

const SCRATCH: u8 = 0;
const OLD: u8 = 1;
const INCREMENTAL: u8 = 2;
const WHOLE: u8 = 3;
const HELD: u8 = 4;

/// A folder that one of cargo's profiles builds in.
fn is_profile(folder: &Path) -> bool {
    folder.join(".fingerprint").is_dir() || LOCKS.iter().any(|name| folder.join(name).is_file())
}

/// The profiles of a build folder, and the build folders of their own inside it.
fn inside_build(folder: &Path, depth: u8, profiles: &mut Vec<PathBuf>, own: &mut Vec<PathBuf>) {
    if is_profile(folder) {
        profiles.push(folder.to_path_buf());
    }
    for (_, each, is_folder) in entries(folder) {
        if !is_folder {
            continue;
        }
        if each.join("CACHEDIR.TAG").is_file() {
            own.push(each);
        } else if depth > 0 && !is_profile(folder) {
            inside_build(&each, depth - 1, profiles, own);
        }
    }
}

/// One unit that cargo built: one crate for one target, such as its library, a binary or a test.
struct Built {
    package: String,
    /// All that is its own.
    paths: Vec<PathBuf>,
    fingerprint: PathBuf,
    /// Its lists of sources, `.d`.
    sources: Vec<PathBuf>,
}

/// The units of a profile, as cargo lays them out: each in `build/<crate>/<hash>`, or before that with a fingerprint in
/// `.fingerprint/<package>-<hash>` and its files in `build` and, by the hash in their names, in `deps` and `examples`.
fn built_units(profile: &Path) -> Vec<Built> {
    let dep_files = |folder: &Path| entries(folder).map(|(_, path, _)| path).filter(|path| path.extension().is_some_and(|end| end == "d")).collect::<Vec<_>>();
    let mut found = Vec::new();
    for (package, path, is_folder) in entries(&profile.join("build")) {
        if !is_folder || hashed(&package).is_some() {
            continue;
        }
        for (_, unit, _) in entries(&path).filter(|(hash, _, _)| is_hash(hash)) {
            let (fingerprint, sources) = (unit.join("fingerprint"), dep_files(&unit.join("out")));
            found.push(Built { package: package.clone(), paths: vec![unit], fingerprint, sources });
        }
    }
    let mut by_hash: HashMap<String, Vec<PathBuf>> = HashMap::new();
    for folder in ["deps", "examples"] {
        for (name, path, _) in entries(&profile.join(folder)) {
            if let Some((_, hash)) = name.split('.').next().unwrap_or_default().rsplit_once('-').filter(|(_, hash)| is_hash(hash)) {
                by_hash.entry(hash.to_string()).or_default().push(path);
            }
        }
    }
    for (name, fingerprint, _) in entries(&profile.join(".fingerprint")) {
        let Some((package, hash)) = name.rsplit_once('-').filter(|(_, hash)| is_hash(hash)) else { continue };
        let mut paths = by_hash.remove(hash).unwrap_or_default();
        let mut sources: Vec<PathBuf> = paths.iter().filter(|path| path.extension().is_some_and(|end| end == "d")).cloned().collect();
        let build = profile.join("build").join(&name);
        if build.is_dir() {
            sources.extend(dep_files(&build));
            paths.push(build);
        }
        paths.push(fingerprint.clone());
        found.push(Built { package: package.to_string(), paths, fingerprint, sources });
    }
    found
}

/// The part of a version that cargo never builds twice beside each other: `1`, `0.7` or `0.0.3`.
fn compatible(version: &str) -> String {
    let parts: Vec<&str> = version.split(['.', '+', '-']).collect();
    let used = parts.iter().position(|part| *part != "0").map_or(parts.len(), |at| at + 1);
    parts[..used.min(parts.len())].join(".")
}

/// From a list of sources: the version of a downloaded crate, and whether clippy was the compiler.
fn told_by(sources: &[PathBuf], package: &str) -> (Option<String>, bool) {
    let (mut version, mut clippy) = (None, false);
    for text in sources.iter().filter_map(|file| fs::read_to_string(file).ok()) {
        clippy |= text.contains("env-dep:CLIPPY");
        let own = format!("/{package}-");
        version = version.or_else(|| {
            text.split("/registry/src/").skip(1).find_map(|rest| {
                let after = &rest[rest.find(&own)? + own.len()..];
                let number = after.split('/').next()?;
                number.starts_with(|c: char| c.is_ascii_digit()).then(|| compatible(number))
            })
        });
    }
    (version, clippy)
}

/// The name of a unit's fingerprint, such as `lib-serde` or `test-integration-test-x`, and what cargo wrote in it.
fn fingerprint(folder: &Path) -> Option<(String, Value)> {
    let file = entries(folder).map(|(_, path, _)| path).find(|path| path.extension().is_some_and(|end| end == "json"))?;
    let said = read_json(&file)?;
    Some((file.file_stem()?.to_str()?.to_string(), said))
}

/// Of each unit what it is: two with one answer are an older and a newer version of the same thing. Not in it is what,
/// changed, makes the old one old: `deps`, `local`, `rustflags` and `rustc`. Without a fingerprint: no answer.
fn kinds(units: &[Built]) -> Vec<Option<String>> {
    let read: Vec<Option<(String, Value)>> = units.iter().map(|unit| fingerprint(&unit.fingerprint)).collect();
    // By the hash that cargo keeps beside each fingerprint, and that those who depend on it carry.
    let mut build_scripts: HashMap<String, String> = HashMap::new();
    let mut found: Vec<Option<String>> = units
        .iter()
        .zip(&read)
        .map(|(unit, read)| {
            let (name, said) = read.as_ref()?;
            if name.starts_with("run-build-script") {
                return None;
            }
            let [target, profile, features, compile_kind, path] = ["target", "profile", "features", "compile_kind", "path"].map(|key| said.get(key));
            let (version, clippy) = told_by(&unit.sources, &unit.package);
            // A downloaded crate's path changes with each version, so the version says which are beside each other.
            let source = version.unwrap_or_else(|| format!("at {}", path.unwrap_or(&Value::Null)));
            let kind = format!("{} {name} {} {} {} {} {source} {clippy}", unit.package, target?, profile?, features?, compile_kind?);
            if name.starts_with("build-script") {
                if let Ok(hash) = fs::read_to_string(unit.fingerprint.join(name)) {
                    build_scripts.insert(hash, kind.clone());
                }
            }
            Some(kind)
        })
        .collect();
    // A run of a build script says nothing of itself (all zero), only which build script it ran.
    for ((unit, read), kind) in units.iter().zip(&read).zip(&mut found) {
        let Some((name, said)) = read.as_ref().filter(|(name, _)| name.starts_with("run-build-script")) else { continue };
        let script = said["deps"][0][3].as_u64().map(|hash| hash.to_le_bytes().iter().map(|byte| format!("{byte:02x}")).collect::<String>());
        let script = script.and_then(|hash| build_scripts.get(&hash));
        *kind = script.map(|script| format!("{} {name} {} run of {script}", unit.package, said["compile_kind"]));
    }
    found
}

/// The last time a unit was written: its files are one or two folders down.
fn written(paths: &[PathBuf]) -> i64 {
    fn down(path: &Path, depth: u8) -> i64 {
        let own = modified(path);
        if depth == 0 {
            return own;
        }
        entries(path).map(|(_, each, _)| down(&each, depth - 1)).fold(own, i64::max)
    }
    paths.iter().map(|path| down(path, 2)).max().unwrap_or(0)
}

/// What can go of one profile: versions of units that a newer one stands beside, and `incremental`. `spare`: the
/// newest `incremental` of a held copy's own comparison build goes only with the whole folder.
fn versions(profile: &Path, place: usize, held: bool, spare: bool, units: &mut Vec<Unit>) {
    let unit = |rank: u8, age: i64, paths: Vec<PathBuf>| Unit { rank, age, place, paths, profiles: vec![profile.to_path_buf()], plain: true };
    let built = built_units(profile);
    let mut groups: HashMap<String, Vec<(i64, Vec<PathBuf>)>> = HashMap::new();
    for (kind, built) in kinds(&built).into_iter().zip(built) {
        if let Some(kind) = kind {
            groups.entry(kind).or_default().push((written(&built.paths), built.paths));
        }
    }
    for mut versions in groups.into_values() {
        versions.sort_by(|a, b| b.cmp(a));
        // A worker goes back and forth between two states, so a young one stays too.
        let old = versions.into_iter().skip(1).filter(|(changed, _)| (*changed as f64) < now() - HOUR);
        units.extend(old.map(|(changed, paths)| unit(OLD, changed, paths)));
    }
    // Their names do not say which target of a crate they are of, so one counts as old only when a day has passed too.
    let mut sessions: HashMap<String, Vec<(i64, PathBuf)>> = HashMap::new();
    for (name, path, _) in entries(&profile.join("incremental")) {
        let of = name.rsplit_once('-').map_or(name.as_str(), |(of, _)| of).to_string();
        sessions.entry(of).or_default().push((newest(&path), path));
    }
    for mut of_one in sessions.into_values() {
        of_one.sort_by(|a, b| b.cmp(a));
        for (at, (changed, path)) in of_one.into_iter().enumerate() {
            if at > 0 && (changed as f64) < now() - DAY {
                units.push(unit(OLD, changed, vec![path]));
            } else if !spare {
                units.push(unit(if held { HELD } else { INCREMENTAL }, changed, vec![path]));
            }
        }
    }
}

/// The last time anything was built in one of these.
fn built(profiles: &[PathBuf]) -> i64 {
    let folders = profiles.iter().flat_map(|profile| ["", "build", "deps", "incremental", ".fingerprint"].map(|name| profile.join(name)));
    folders.map(|folder| modified(&folder)).max().unwrap_or(0)
}

/// What can go of one build folder, or of another folder that git ignores.
fn units_of(folder: &Path, place: usize, held: bool, spare: bool, used: i64, units: &mut Vec<Unit>) {
    let cache = folder.file_name().is_some_and(|name| name == "node_modules" || name == "__pycache__");
    if !folder.join("CACHEDIR.TAG").is_file() {
        if !held {
            units.push(Unit { rank: WHOLE, age: used, place, paths: vec![folder.to_path_buf()], profiles: Vec::new(), plain: cache });
        }
        return;
    }
    let (mut profiles, mut own) = (Vec::new(), Vec::new());
    inside_build(folder, 2, &mut profiles, &mut own);
    for profile in &profiles {
        versions(profile, place, held, spare, units);
    }
    let last = built(&profiles);
    for each in own {
        let (mut inner, mut deeper) = (Vec::new(), Vec::new());
        inside_build(&each, 2, &mut inner, &mut deeper);
        let changed = built(&inner).max(modified(&each));
        // A build folder of its own, such as one of a comparison. In a held copy it may be the "before" that runs hours
        // later, so it goes last. In a free one, beside a folder that was used since, it is an old version of that.
        let goes = if held { (changed as f64) < now() - DAY } else { changed < last && (changed as f64) < now() - HOUR };
        if goes {
            units.push(Unit { rank: if held { HELD } else { OLD }, age: changed, place, paths: vec![each.clone()], profiles: inner, plain: false });
        }
        units_of(&each, place, held, held, used, units);
    }
    if !held {
        units.push(Unit { rank: WHOLE, age: used.max(last), place, paths: vec![folder.to_path_buf()], profiles, plain: false });
    }
}

/// The folders below that say they hold a cache.
fn tagged(folder: &Path, depth: u8, found: &mut Vec<PathBuf>) {
    for (_, each, is_folder) in entries(folder) {
        if is_folder && each.join("CACHEDIR.TAG").is_file() {
            found.push(each);
        } else if is_folder && depth > 0 {
            tagged(&each, depth - 1, found);
        }
    }
}

/// When a copy was last handed out or used by git.
fn used(copy: &Path) -> i64 {
    let said = fs::read_to_string(copy.join(".git")).unwrap_or_default();
    let own = said.trim().strip_prefix("gitdir: ").map(PathBuf::from);
    own.map_or_else(|| modified(copy), |own| modified(&own.join("index")).max(modified(&own.join("HEAD"))))
}

fn collect(caller: &Caller, projects: &[Project], places: &[Place]) -> Vec<Unit> {
    let mut units = Vec::new();
    for (at, place) in places.iter().enumerate() {
        let project = &projects[place.project];
        let held = project.holds(&place.name);
        if place.scratch || project.notes.is_none() {
            // Not what git ignores: only what says itself that it is a build's.
            if !held || !place.scratch {
                let mut found = Vec::new();
                tagged(&place.path, 3, &mut found);
                for folder in found {
                    let (mut profiles, mut own) = (Vec::new(), Vec::new());
                    inside_build(&folder, 2, &mut profiles, &mut own);
                    let rank = if place.scratch { SCRATCH } else { WHOLE };
                    units.push(Unit { rank, age: modified(&folder), place: at, paths: vec![folder], profiles, plain: false });
                }
            }
            continue;
        }
        let used = used(&place.path);
        for name in ignored(caller, &place.path).unwrap_or_default() {
            let path = place.path.join(crate::repo::path(name.trim_end_matches('/')));
            // A repository cloned into the copy has work of its own.
            if path.join(".git").exists() {
                continue;
            }
            if path.is_dir() && !path.is_symlink() {
                units_of(&path, at, held, false, used, &mut units);
            // A small file frees little, and may be one that someone wrote, such as settings.
            } else if !held && fs::symlink_metadata(&path).is_ok_and(|about| about.len() >= SMALL) {
                units.push(Unit { rank: WHOLE, age: used, place: at, paths: vec![path], profiles: Vec::new(), plain: false });
            }
        }
    }
    units.sort_by_key(|unit| (unit.rank >= INCREMENTAL && WARM.contains(&places[unit.place].name.as_str()), unit.rank, unit.age));
    units
}

/// Cargo's locks of these build folders, held. None: a build is at work.
fn locked(profiles: &[PathBuf]) -> Option<Vec<File>> {
    let mut held = Vec::new();
    for file in profiles.iter().flat_map(|profile| LOCKS.map(|name| profile.join(name))) {
        if let Ok(file) = OpenOptions::new().read(true).write(true).open(file) {
            agent_base::sys::lock(&file, false).then_some(())?;
            held.push(file);
        }
    }
    Some(held)
}

/// Removes one thing. Returns what that freed.
fn remove_unit(unit: &Unit, named: &HashSet<String>, trash: &Path, count: &mut u64) -> u64 {
    let Some(_cargo) = locked(&unit.profiles) else { return 0 };
    let keep = |file: &Path| {
        let name = file.file_name().and_then(|name| name.to_str()).unwrap_or("");
        let picture = file.extension().and_then(|end| end.to_str()).is_some_and(|end| PICTURES.contains(&end.to_ascii_lowercase().as_str()));
        // A repository cloned in there has work of its own.
        is_named(named, file) || file.join(".git").exists() || !unit.plain && (picture && !file.is_dir() || name == "CACHEDIR.TAG" || LOCKS.contains(&name))
    };
    let mut freed = 0;
    for path in &unit.paths {
        if !unit.plain {
            freed += delete(path, &keep);
        } else if !is_named(named, path) {
            // Out of cargo's sight at once, then removed with time.
            *count += 1;
            let gone = trash.join(format!("{}-{count}", std::process::id()));
            if fs::rename(path, &gone).is_ok() {
                freed += delete(&gone, &|_| false);
            }
        }
    }
    freed
}

/// Rooms of processes that are gone, and temporary files whose task or check has ended.
fn leftovers(projects: &[Project], running: &Running) {
    let gone = |pid: &str| pid.parse::<i32>().is_ok_and(|pid| unsafe { libc::kill(pid, 0) } != 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH));
    let ours = |path: &Path| fs::symlink_metadata(path).is_ok_and(|about| about.is_dir() && about.uid() == agent_base::sys::uid());
    for (name, path, _) in entries(&tmp::passing()) {
        let pid = name.strip_prefix("agent-room-").and_then(|rest| rest.split_once('-'));
        if pid.is_some_and(|(pid, _)| gone(pid)) && ours(&path) {
            let _ = fs::remove_file(path.join("door"));
            let _ = fs::remove_dir(&path);
        }
    }
    let folder = tmp::folder();
    if !ours(&folder) {
        return;
    }
    let day_old = |path: &Path| (newest(path) as f64) < now() - DAY;
    for (name, path, _) in entries(&folder) {
        let Some((key, of)) = name.split_once('-') else { continue };
        let Some(project) = projects.iter().find(|project| tmp::key(&project.slots) == key) else {
            // Of a project whose copies are gone, or of another cache folder.
            if day_old(&path) {
                delete(&path, &|_| false);
            }
            continue;
        };
        let keep = |file: &Path| is_named(&project.named, file);
        let inside = entries(&path).map(|(_, each, _)| each);
        if of == "other" {
            inside.filter(|each| day_old(each)).for_each(|each| {
                delete(&each, &keep);
            });
        } else if let Some(pid) = of.strip_prefix('c') {
            if gone(pid) && (modified(&path) as f64) < now() - HOUR {
                delete(&path, &keep);
            }
        } else if let Some(bundle) = of.strip_prefix('b').and_then(|rest| rest.parse::<i64>().ok()) {
            // Of a bundle that waits for its next worker, as long as that takes.
            if project.held.is_some() && !project.open.contains(&bundle) && (newest(&path) as f64) < now() - DAY {
                delete(&path, &keep);
            }
        } else if !project.holds(of) && !running.under(&project.slots.join(of)) {
            inside.for_each(|each| {
                delete(&each, &keep);
            });
        }
    }
}

fn sweep(caller: &Caller, cache: &Path) {
    let file = cache.join("disk.json");
    let state = read_json(&file).unwrap_or_default();
    let trash = cache.join(".trash");
    // What a sweep that was stopped left there.
    delete(&trash, &|_| false);
    let _ = fs::create_dir_all(&trash);
    let projects: Vec<Project> = entries(cache).filter(|(name, _, is_folder)| *is_folder && !matches!(name.as_str(), ".trash" | "began" | "builds")).map(|(_, path, _)| project(path)).collect();
    let mut places = Vec::new();
    for (at, project) in projects.iter().enumerate() {
        for (name, path, is_folder) in entries(&project.slots) {
            let number = |text: &str| !text.is_empty() && text.bytes().all(|c| c.is_ascii_digit());
            let scratch = name.strip_prefix("scratch-").filter(|rest| number(rest)).map(String::from);
            let copy = number(&name) || WARM.contains(&name.as_str()) || matches!(name.as_str(), "base" | "build" | "daily" | "quick");
            if is_folder && (copy || scratch.is_some()) {
                places.push(Place { project: at, path, scratch: scratch.is_some(), name: scratch.unwrap_or(name) });
            }
        }
    }
    let temporary = tmp::folder();
    let below: [&Path; 2] = [cache, &temporary];
    let mut running = Running::look(&below);
    leftovers(&projects, &running);
    // Apart from the state, which each look reads.
    let remembered = cache.join("disk-sizes.json");
    let before = read_json(&remembered).and_then(|sizes| sizes.as_object().cloned()).unwrap_or_default();
    let mut sizes = Sizes { before, after: Map::new(), seen: HashSet::new() };
    let kept: Vec<(u64, usize, PathBuf)> = projects.iter().enumerate().flat_map(|(at, project)| entries(&project.slots).map(move |(_, path, _)| (at, path))).map(|(at, path)| (sizes.of(&path), at, path)).collect();
    let others = entries(cache).filter(|(name, _, is_folder)| !*is_folder || name == "began" || name == "builds").map(|(_, path, _)| sizes.of(&path)).sum::<u64>();
    let mut total = others + sizes.of(&temporary) + kept.iter().map(|(size, _, _)| size).sum::<u64>();
    let (disk, free) = space(caller, cache);
    // The largest that a project asks for: a small one of a trial must not empty the caches of all others.
    let set = projects.iter().filter_map(|project| project.set).max();
    let most = limit(total, set, disk, free);
    if total > most {
        let mut count = 0;
        for unit in collect(caller, &projects, &places) {
            if total <= most {
                break;
            }
            // A command may have started since.
            if running.looked.elapsed().as_secs() >= 1 {
                running = Running::look(&below);
            }
            let place = &places[unit.place];
            let Some(_held) = place.free(&projects, &running) else { continue };
            total = total.saturating_sub(remove_unit(&unit, &projects[place.project].named, &trash, &mut count));
        }
    }
    let _ = fs::remove_dir(&trash);
    let mut told = state["told"].as_str().unwrap_or("").to_string();
    if total <= most {
        told.clear();
    } else if let Some((_, at, path)) = kept.iter().max_by_key(|(size, _, _)| size) {
        // Once, to the lead of the project that keeps the most.
        let largest = path.to_string_lossy().into_owned();
        if told != largest && projects[*at].notes.is_some() {
            let gb = |bytes: u64| bytes as f64 / 1e9;
            let size = sizes.of(path);
            let line = format!("Disk: the harness keeps {:.0} GB, over its limit of {:.0} GB. What is left is in use or not surely a build result, and stays. The largest: {largest} ({:.0} GB).", gb(total), gb(most), gb(size));
            let _ = fs::write(projects[*at].slots.join("disk-note"), line);
            told = largest;
        }
    }
    write_json(&remembered, &Value::Object(sizes.after));
    write_json(&file, &json!({"at": now(), "free": space(caller, cache).1, "total": total, "limit": most, "told": told}));
}
