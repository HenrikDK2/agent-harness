//! The repository, its folders, and the list on disk under its lock.

use serde_json::{json, Value};
use std::cell::{Cell, Ref, RefCell};
use std::fmt::Display;
use std::fs::{self, File, FileTimes};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use crate::{stop, stopped, Caller, Error, Result};
use crate::sys;
use super::*;

/// Whether cloud-setup.sh set this machine up, to be thrown away. It is not the user's computer, so no worker is held back
/// here, neither by the `workers` that was committed for that one nor by this one's memory and load.
pub fn unlimited(caller: &Caller) -> bool {
    caller.home().join(".local/state/agent-harness/throwaway").exists()
}

/// See `Repo::known`.
const KNOWN: &str = "known.json";

/// One held lock. It ends when this is dropped.
pub struct Lock(File);

pub struct Repo<'c> {
    pub caller: &'c Caller,
    /// The folder of the project that the command runs in.
    pub here: PathBuf,
    /// `.git/agent`
    pub home: PathBuf,
    /// `tasks.json`
    pub file: PathBuf,
    pub slots: PathBuf,
    pub main: String,
    checkout: RefCell<Option<PathBuf>>,
    config: RefCell<Config>,
    /// Whether there are settings at all, and whether the file has unsaved changes.
    pub known: Cell<bool>,
    pub unsaved: Cell<bool>,
    /// Whether this command holds the list now.
    changing: Cell<bool>,
}

impl<'c> Repo<'c> {
    pub fn open(caller: &'c Caller) -> Result<Repo<'c>> {
        let repo = Repo::look(caller)?;
    repo.set_checkout(repo.main_folder()?);
    let config = repo.settings()?;
    repo.set_config(config);
    if let Some(style) = &repo.config().style {
        if repo.known(&Value::Null)["style_rule"].as_str() != Some(style.as_str()) {
            repo.change(|book| crate::checks::use_style(&repo, book, repo.known(book), style))?;
        }
    }
    Ok(repo)
    }

    /// Only the folders and the name of main, read without starting git: for what only looks at the list.
    /// `checkout` and `config` are not filled in.
    pub fn look(caller: &'c Caller) -> Result<Repo<'c>> {
        let (common, here) = places(caller)?;
        let stem = if common.file_name().is_some_and(|name| name == ".git") { common.parent().and_then(Path::file_name) } else { common.file_stem() };
        let cache = match caller.var_os("XDG_CACHE_HOME").filter(|folder| !folder.is_empty()) {
            Some(folder) => caller.folder.join(folder),
            None => caller.home().join(".cache"),
        };
        let mut slot = stem.unwrap_or_default().to_os_string();
        slot.push(format!("-{}", &sha1(common.as_os_str().as_bytes())[..8]));
        let home = common.join("agent");
        let mut repo = Repo {
            caller,
            here,
            file: home.join("tasks.json"),
            home,
            slots: resolved(&cache).join("agent-harness").join(slot),
            main: String::new(),
            checkout: RefCell::new(None),
            config: RefCell::new(Config::default()),
            known: Cell::new(false),
            unsaved: Cell::new(false),
            changing: Cell::new(false),
        };
        repo.main = repo.main_branch()?;
        Ok(repo)
    }

    fn common(&self) -> &Path {
        self.home.parent().unwrap_or(&self.home)
    }

    /// Whether the caller is in an added worktree of a repository that has a folder of its own.
    pub fn in_added_worktree(&self) -> bool {
        self.common().file_name().is_some_and(|name| name == ".git") && self.common().parent() != Some(&self.here)
    }

    /// Where main is checked out. Python's `repo.checkout`.
    pub fn checkout(&self) -> Option<PathBuf> {
        self.checkout.borrow().clone()
    }

    pub fn set_checkout(&self, folder: Option<PathBuf>) {
        *self.checkout.borrow_mut() = folder;
    }

    /// Do not hold this over `set_config`.
    pub fn config(&self) -> Ref<'_, Config> {
        self.config.borrow()
    }

    pub fn set_config(&self, config: Config) {
        *self.config.borrow_mut() = config;
    }

    pub fn main_folder(&self) -> Result<Option<PathBuf>> {
        Ok(self.trees()?.into_iter().find_map(|(path, branch)| {
        let branch = if branch.is_empty() { self.busy_with(&path) } else { branch };
        (branch == self.main).then_some(path)
    }))
    }

    /// (folder, branch) of each worktree.
    pub fn trees(&self) -> Result<Vec<(PathBuf, String)>> {
        let common = self.common();
    // The folder of the repository itself, then the added ones.
    let mut found = Vec::new();
    if common.file_name().is_some_and(|name| name == ".git") {
        if let Some(folder) = common.parent() {
            found.push((folder.to_path_buf(), common.join("HEAD")));
        }
    }
    let mut added: Vec<_> = fs::read_dir(common.join("worktrees")).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    added.sort();
    for admin in added {
        let Ok(link) = fs::read(admin.join("gitdir")) else { continue };
        let link = admin.join(path(decode(&link).trim_end_matches('\n')));
        if let Some(folder) = link.parent() {
            found.push((resolved(folder), admin.join("HEAD")));
        }
    }
    Ok(found
        .into_iter()
        .filter_map(|(folder, head)| match head_branch(&head)? {
            branch if !branch.is_empty() => Some((folder, branch)),
            _ => (folder.parent() != Some(&self.slots)).then(|| (folder, String::new())),
        })
        .collect())
    }

    /// The branch that a half-done rebase or bisect in this folder will move or return to.
    pub fn busy_with(&self, path: &Path) -> String {
        for name in ["rebase-merge/head-name", "rebase-apply/head-name", "BISECT_START"] {
        if let Ok(said) = git_file(self.caller, path, name).and_then(|file| Ok(fs::read(file)?)) {
            let said = decode(&said);
            return said.trim().strip_prefix("refs/heads/").unwrap_or(said.trim()).to_string();
        }
    }
    String::new()
    }

    pub fn main_branch(&self) -> Result<String> {
        // Every folder reads the same file, saved or not, so that a worker's copy cannot see another branch than the manager.
    let common = self.common();
    let plain = common.file_name().is_some_and(|name| name == ".git");
    let worker = self.worker_slot().is_some();
    let mut named = String::new();
    if plain || !worker {
        let folder = if plain { common.parent().unwrap_or(common) } else { &self.here };
        if let Ok(found) = read_config(&folder.join(CONFIG)) {
            named = found.get("main").and_then(Value::as_str).unwrap_or_default().to_string();
        }
    }
    let saved = self.home.join("main");
    let kept = if saved.is_file() { decode(&fs::read(&saved)?) } else { String::new() };
    for name in [named.as_str(), &kept, "main", "master"] {
        if !name.is_empty() && self.has_branch(name)? {
            if name == named && kept != name && self.home.is_dir() {
                fs::write(&saved, os(name).as_bytes())?;
            }
            return Ok(name.to_string());
        }
    }
    // The current branch is a guess for a repository that was never set up. In a worker's copy it is the task's.
    if !worker {
        let guess = git(self.caller, &["branch", "--show-current"], &self.caller.folder)?;
        if !guess.is_empty() && self.has_branch(&guess)? {
            return Ok(guess);
        }
    }
    if git_fine(self.caller, &["rev-parse", "-q", "--verify", "HEAD"], &self.caller.folder)?.status.success() {
        return stop(format!("No branch is checked out here, so it is not clear where work goes. Name it in {CONFIG}: main = \"BRANCH\""));
    }
    stop("This repository has no commits yet, and workers see only what is committed. First put secrets and build output in .gitignore. \
          Then: git add -A && git commit --allow-empty -m Start")
    }

    fn has_branch(&self, name: &str) -> Result<bool> {
        let common = self.common();
        // Read here, as this is asked at every command. git checks what is not plainly there.
        let full = format!("refs/heads/{name}");
        let plain = !name.split('/').any(|part| part.is_empty() || part.starts_with('.'));
        if plain && !common.join("reftable").is_dir() {
            if fs::read(common.join(path(&full))).is_ok_and(|said| said.len() > 40) {
                return Ok(true);
            }
            let packed = fs::read(common.join("packed-refs")).map(|all| decode(&all)).unwrap_or_default();
            if packed.lines().any(|line| line.split_once(' ').is_some_and(|(_, found)| found == full)) {
                return Ok(true);
            }
        }
        Ok(git_fine(self.caller, &["rev-parse", "-q", "--verify", &full], &self.caller.folder)?.status.success())
    }

    pub fn settings(&self) -> Result<Config> {
        // Main's settings, so a task cannot loosen the check that judges it.
    let shown = git_fine(self.caller, &["show", &format!("{}:{CONFIG}", self.main)], &self.caller.folder)?;
    let (committed, good) = (shown.status.success(), self.home.join("settings.toml"));
    let checkout = self.checkout();
    let file = checkout.as_deref().unwrap_or(&self.here).join(CONFIG);
    // Until it is committed, the file may be on a branch that nobody has open now.
    let text = if committed {
        decode(&shown.stdout)
    } else if file.is_file() || good.is_file() {
        decode(&fs::read(if file.is_file() { &file } else { &good })?)
    } else {
        String::new()
    };
    self.known.set(!text.is_empty());
    self.unsaved.set(checkout.is_some() && committed && file.is_file() && decode(&fs::read(&file)?) != text);
    let found = match parse_config(&text) {
        Ok(found) => found,
        Err(Error::Stop(why)) if good.is_file() => {
            self.caller.warn(format!("agent task: {why}\nUsing the last settings that worked. Fix {CONFIG} on {}.", self.main));
            return Ok(Config::default().with(&parse_config(&decode(&fs::read(&good)?))?));
        }
        Err(why) => return Err(why),
    };
    if !text.is_empty() && self.home.is_dir() && (!good.is_file() || decode(&fs::read(&good)?) != text) {
        fs::write(&good, os(&text).as_bytes())?;
    }
    Ok(Config::default().with(&found))
    }

    /// The copy with this number, or "build". For a task: `slot(task.text("slot"))`.
    pub fn slot(&self, number: impl Display) -> PathBuf {
        self.slots.join(number.to_string())
    }

    /// For what the worker in that copy tries out.
    pub fn scratch(&self, number: impl Display) -> PathBuf {
        self.slots.join(format!("scratch-{number}"))
    }

    /// The copy this command runs in, or None for a manager, a judge or a person.
    pub fn worker_slot(&self) -> Option<i64> {
        let name = self.here.file_name()?.to_str()?;
        (self.here.parent() == Some(&self.slots) && name.bytes().all(|c| c.is_ascii_digit())).then(|| name.parse().ok())?
    }

    /// One at a time. With `busy`, refuse with that text instead of waiting. With `task`, it shows that it is alive meanwhile.
    pub fn lock(&self, name: &str, busy: &str, task: Option<&Value>) -> Result<Lock> {
        fs::create_dir_all(&self.home)?;
    let file = File::create(self.home.join(format!("{name}.lock")))?;
    if !sys::lock(&file, false) {
        if !busy.is_empty() {
            return stop(busy);
        }
        match task {
            None => await_lock(&file, None)?,
            Some(task) => {
                self.caller.warn("agent task: waiting for another task to land or be compared with main. That can take several checks. Do not stop this");
                let logs = self.home.join("logs");
                fs::create_dir_all(&logs)?;
                let pid = std::process::id();
                let alive = logs.join(format!("running-{}-{pid}", task.id()));
                // Like a running check, so `drop` stops this too.
                let waited = fs::write(&alive, format!("0 -\n{pid} {}", started(pid as i32))).map_err(Error::from).and_then(|()| await_lock(&file, Some(&alive)));
                let _ = fs::remove_file(&alive);
                waited?;
            }
        }
    }
    Ok(Lock(file))
    }

    pub fn is_free(&self, name: &str) -> bool {
        self.lock(name, "in use", None).is_ok()
    }

    /// Whether this file is something to look at, by the project's own list.
    pub fn people_see(&self, name: &str) -> bool {
        let name = format!("{name}/");
    self.config().seen.iter().any(|each| name.starts_with(&format!("{}/", each.trim_end_matches('/'))))
    }

    pub fn finishing(&self, task: &Value) -> bool {
        task.str("state") == "running" && !self.is_free(&format!("finish-{}", task.text("slot")))
    }

    /// How many more workers may start now. The list offers by this and `start` refuses by it, so a copy that is only
    /// kept, or a check left running in one, takes no worker's place.
    pub fn free_places(&self, book: &Value) -> usize {
        if unlimited(self.caller) {
            return usize::MAX;
        }
        // A worker that waits for a verdict keeps its place: it goes on soon, and no more than these may work at once.
        // One on another machine takes no place here.
        let works = |task: &&Value| task.str("state") == "running" && !crate::wrap::away::is_away(task) && !self.finishing(task) || task.str("state") == "judging" && crate::start::awaited(self, task);
        let at_work = book.list("tasks").iter().filter(works).count();
        (self.config().workers - at_work as i64).max(0) as usize
    }

    /// Python's `with repo.book() as book:`. Lock, read once, run, and when it worked and something changed,
    /// write once, on disk before this returns. After an error nothing is saved. Say nothing to the caller inside.
    /// It does not nest (that is a fault, not a deadlock): pass `book` down instead.
    pub fn change<T>(&self, what: impl FnOnce(&mut Value) -> Result<T>) -> Result<T> {
        if self.changing.replace(true) {
        return Err(Error::Fault("the list is already open in this command".into()));
    }
    let done = self.lock("tasks", "", None).and_then(|_held| {
        let mut book = self.load(false)?;
        let before = book.clone();
        crate::outline::settle(&mut book);
        let done = what(&mut book)?;
        crate::unjudged::pass(&mut book)?;
        stopped()?;
        if book != before {
            self.save(&mut book)?;
        }
        Ok(done)
    });
    self.changing.set(false);
    done
    }

    /// The list to look at, without `events`, `known` and each task's `live` and `live_now`, which are most of a
    /// long list and take most of the time to read. `show` needs none of them.
    pub fn glance(&self) -> Result<Value> {
        self.load(true)
    }

    fn load(&self, lean: bool) -> Result<Value> {
        let mut book = json!({"next": 1, "paused": "", "tasks": [], "events": []});
        let files: Vec<PathBuf> = [self.file.clone(), self.file.with_extension("bak")].into_iter().filter(|file| file.exists()).collect();
        for file in &files {
            match parse_list(fs::read(file)?, lean) {
                Some(found) => {
                    if let Value::Object(book) = &mut book {
                        book.extend(found);
                    }
                    return Ok(book);
                }
                None => self.caller.warn(format!("agent task: {} is damaged", text(file))),
            }
        }
        if files.is_empty() {
            return Ok(book);
        }
        let names: Vec<String> = files.iter().map(|file| text(file)).collect();
        stop(format!("The list of tasks cannot be read. Tell the user. To begin a new list, they move these away: {}", names.join(" ")))
    }

    /// What main was last seen to fail with: a file of its own, as it is long and only a check needs it. Lists of older
    /// versions held it, so theirs is read until the file is written.
    pub fn known(&self, book: &Value) -> Value {
        let held = fs::read(self.home.join(KNOWN)).ok().and_then(|text| serde_json::from_slice(&text).ok());
        held.or_else(|| book.get("known").cloned()).unwrap_or_else(|| json!({}))
    }

    /// Only with the list locked.
    pub fn note_known(&self, known: &Value) -> Result<()> {
        let fresh = self.home.join(KNOWN).with_extension("new");
        fs::write(&fresh, list_bytes(known)?)?;
        fs::rename(fresh, self.home.join(KNOWN))?;
        Ok(())
    }

    fn save(&self, book: &mut Value) -> Result<()> {
        if let Some(old) = book.as_object_mut().and_then(|book| book.shift_remove("known")) {
            if !self.home.join(KNOWN).exists() {
                self.note_known(&old)?;
            }
        }
        if let Some(events) = book.get_mut("events").and_then(Value::as_array_mut) {
            events.drain(..events.len().saturating_sub(1000));
        }
        let fresh = self.file.with_extension("new");
        let mut out = File::create(&fresh)?;
        out.write_all(&list_bytes(book)?)?;
        out.sync_all()?;
        if self.file.exists() {
            let backup = self.file.with_extension("bak");
            fs::copy(&self.file, &backup)?;
            let times = FileTimes::new().set_modified(fs::metadata(&self.file)?.modified()?);
            let _ = File::options().write(true).open(&backup).and_then(|file| file.set_times(times));
        }
        fs::rename(&fresh, &self.file)?;
        Ok(())
    }

    /// The list, only to look at.
    pub fn read(&self) -> Result<Value> {
        // A change replaces the whole file at once, so looking needs no lock.
    self.load(false)
    }
}

/// The real path of as much as is there.
fn resolved(folder: &Path) -> PathBuf {
    if let Ok(real) = fs::canonicalize(folder) {
        return real;
    }
    match (folder.parent(), folder.file_name()) {
        (Some(parent), Some(name)) => resolved(parent).join(name),
        _ => folder.to_path_buf(),
    }
}

/// The folder all copies share, and the one the caller is in.
fn places(caller: &Caller) -> Result<(PathBuf, PathBuf)> {
    // The usual case is read here. git has the words for all others.
    let from = resolved(&caller.folder);
    let usual = caller.var_os("GIT_DIR").is_none() && caller.var_os("GIT_WORK_TREE").is_none() && !from.iter().any(|part| part == ".git");
    for folder in from.ancestors().filter(|_| usual) {
        let link = folder.join(".git");
        let admin = if link.is_dir() {
            link
        } else if let Ok(said) = fs::read(&link) {
            match decode(&said).trim_end_matches('\n').strip_prefix("gitdir: ") {
                Some(to) => folder.join(path(to)),
                None => break,
            }
        } else {
            continue;
        };
        if !admin.join("HEAD").is_file() {
            break;
        }
        let common = match fs::read(admin.join("commondir")) {
            Ok(said) => admin.join(path(decode(&said).trim_end_matches('\n'))),
            Err(_) => admin,
        };
        return Ok((resolved(&common), folder.to_path_buf()));
    }
    let run = git_fine(caller, &["rev-parse", "--path-format=absolute", "--git-common-dir", "--show-toplevel"], &caller.folder)?;
    let said = decode(&run.stdout);
    let mut lines = said.lines();
    match (run.status.success(), lines.next(), lines.next()) {
        (true, Some(common), Some(here)) => Ok((path(common), path(here))),
        _ if said.is_empty() => stop("This is not a git repository. Go to the project, or run `git init` and commit once."),
        _ => stop(format!("This folder holds no files of the project: {}", decode(&run.stderr).trim())),
    }
}

/// The branch a HEAD file names, empty when detached.
fn head_branch(head: &Path) -> Option<String> {
    let said = decode(&fs::read(head).ok()?);
    Some(said.trim_end().strip_prefix("ref: refs/heads/").unwrap_or_default().to_string())
}

/// The files that fit a pattern of names, each with at most one `*`.
pub(crate) fn matching(folder: &Path, pattern: &str) -> Vec<PathBuf> {
    let (first, rest) = pattern.split_once('/').map_or((pattern, None), |(first, rest)| (first, Some(rest)));
    let here: Vec<PathBuf> = match first.split_once('*') {
        None => Some(folder.join(first)).filter(|file| file.exists()).into_iter().collect(),
        Some((start, end)) => fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.as_bytes();
                name.len() >= start.len() + end.len() && name.starts_with(start.as_bytes()) && name.ends_with(end.as_bytes())
            })
            .map(|entry| entry.path())
            .collect(),
    };
    match rest {
        None => here,
        Some(rest) => here.iter().flat_map(|folder| matching(folder, rest)).collect(),
    }
}

/// Wait in the kernel for a lock, and until then for a signal to stop. `alive` is touched once a minute.
fn await_lock(file: &File, alive: Option<&Path>) -> Result<()> {
    let held = file.try_clone()?;
    let (ready, done) = std::io::pipe()?;
    // The lock belongs to the open file, so the other thread takes it for this one.
    std::thread::spawn(move || {
        sys::lock(&held, true);
        drop(done);
    });
    loop {
        let mut waits = [ready.as_raw_fd(), crate::signal_fd()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        unsafe { libc::poll(waits.as_mut_ptr(), 2, if alive.is_some() { 60_000 } else { -1 }) };
        stopped()?;
        if waits[0].revents != 0 {
            return Ok(());
        }
        if let Some(alive) = alive {
            let _ = File::options().write(true).open(alive).and_then(|file| file.set_modified(SystemTime::now()));
        }
    }
}
