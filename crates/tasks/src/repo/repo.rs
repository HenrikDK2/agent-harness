//! The repository, its settings, and the list of tasks on disk.
//!
//! The list and each task are `serde_json::Value`, keys in their order, so that what nobody here knows
//! stays. Read fields with `Fields`, write them as `task["state"] = "open".into()`.
//! To take a field away use `shift_remove`, which keeps the order.

use serde::de::{DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::{json, Map, Value};
use std::cell::{Cell, Ref, RefCell};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{self, File, FileTimes};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::{stop, stopped, Caller, Error, Result};
use crate::sys;

// ---------------------------------------------------------------- names
// A file name is any bytes. Here it is a `String`: a byte that is not UTF-8 is a character of its own
// (Python's surrogate \udcXX, which Rust cannot hold, moved up to U+10FFXX). `decode` where names come in,
// `os` or `path` where they go out. The list on disk has Python's form.

const ESCAPED: u32 = 0x10FF00;

fn escaped(c: char) -> Option<u8> {
    let at = (c as u32).checked_sub(ESCAPED)?;
    (0x80..=0xFF).contains(&at).then_some(at as u8)
}

/// Bytes from git, the disk, the command line or the environment, as text.
pub fn decode(bytes: &[u8]) -> String {
    let byte = |b: u8| char::from_u32(ESCAPED + u32::from(b)).unwrap_or('?');
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            // One that looks like an escaped byte is taken apart too, so that the way back is exact.
            match escaped(c) {
                Some(_) => text.extend(c.encode_utf8(&mut [0; 4]).bytes().map(byte)),
                None => text.push(c),
            }
        }
        text.extend(chunk.invalid().iter().map(|&b| byte(b)));
    }
    text
}

/// The bytes again, for a program's argument or a file's name.
pub fn os(text: &str) -> OsString {
    let mut bytes = Vec::with_capacity(text.len());
    for c in text.chars() {
        match escaped(c) {
            Some(b) => bytes.push(b),
            None => bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    OsString::from_vec(bytes)
}

/// A name as a path. Use it for every name from the list or from git: `folder.join(path(name))`.
pub fn path(name: &str) -> PathBuf {
    PathBuf::from(os(name))
}

/// A path as text.
pub fn text(path: &Path) -> String {
    decode(path.as_os_str().as_bytes())
}

/// What is printed: an escaped byte reads `\udcff`, as Python prints it.
pub fn shown(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.chars().any(|c| escaped(c).is_some()) {
        return text.into();
    }
    text.chars().map(|c| escaped(c).map_or_else(|| c.to_string(), |b| format!("\\udc{b:02x}"))).collect::<String>().into()
}

pub const CONFIG: &str = ".agent.toml";
pub const DAY: f64 = 24.0 * 3600.0;
/// Personal settings that would stop or change what happens here.
pub const PLAIN: [&str; 4] = ["-c", "merge.ff=true", "-c", "commit.gpgsign=false"];

/// What the user alone can decide. All else is for the manager.
pub const ONLY: [(&str, &str); 6] = [
    ("login", "a login or key that only they have"),
    ("money", "it costs money"),
    ("publish", "something leaves this computer"),
    ("delete", "something of theirs is lost for good"),
    ("files", "their own open or unsaved files"),
    ("wish", "nothing they ever wrote or showed tells what they want"),
];

/// The strongest model of each provider.
pub fn dearest(model: &str) -> bool {
    let model = model.to_ascii_lowercase();
    ["opus", "fable", "astra"].iter().any(|name| model.contains(name))
}

/// Reading a task or the list. A missing field reads as empty.
pub trait Fields {
    fn str(&self, key: &str) -> &str;
    fn int(&self, key: &str) -> i64;
    fn num(&self, key: &str) -> f64;
    /// As Python sees it: there, and not null, false, 0, "", [] or {}.
    fn is(&self, key: &str) -> bool;
    fn list(&self, key: &str) -> &[Value];
    fn strs(&self, key: &str) -> Vec<&str>;
    /// A number or word as text without quotes, such as `slot` (3 or "build").
    fn text(&self, key: &str) -> String;
    fn id(&self) -> i64 {
        self.int("id")
    }
    /// The list at `key`, made when missing. For `append`.
    fn list_mut(&mut self, key: &str) -> &mut Vec<Value>;
}

impl Fields for Value {
    fn str(&self, key: &str) -> &str {
        self.get(key).and_then(Value::as_str).unwrap_or("")
    }
    fn int(&self, key: &str) -> i64 {
        self.get(key).and_then(|value| value.as_i64().or_else(|| value.as_f64().map(|number| number as i64))).unwrap_or(0)
    }
    fn num(&self, key: &str) -> f64 {
        self.get(key).and_then(Value::as_f64).unwrap_or(0.0)
    }
    fn is(&self, key: &str) -> bool {
        match self.get(key) {
            None | Some(Value::Null) => false,
            Some(Value::Bool(it)) => *it,
            Some(Value::Number(it)) => it.as_f64() != Some(0.0),
            Some(Value::String(it)) => !it.is_empty(),
            Some(Value::Array(it)) => !it.is_empty(),
            Some(Value::Object(it)) => !it.is_empty(),
        }
    }
    fn list(&self, key: &str) -> &[Value] {
        self.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
    }
    fn strs(&self, key: &str) -> Vec<&str> {
        self.list(key).iter().filter_map(Value::as_str).collect()
    }
    fn text(&self, key: &str) -> String {
        match self.get(key) {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(it)) => it.clone(),
            Some(other) => other.to_string(),
        }
    }
    fn list_mut(&mut self, key: &str) -> &mut Vec<Value> {
        let value = &mut self[key];
        if !value.is_array() {
            *value = json!([]);
        }
        match value {
            Value::Array(list) => list,
            _ => unreachable!(),
        }
    }
}

/// What git printed, whatever its exit code. `given` is its input.
pub fn git_with(caller: &Caller, args: &[&str], cwd: &Path, env: &[(&str, &str)], given: Option<&[u8]>) -> Result<Output> {
    // The project's hooks are for people. They run when main moves, not for the bookkeeping in the copies.
    let hooks: &[&str] = if args.first() == Some(&"rev-parse") || args.contains(&"--ff-only") { &[] } else { &["-c", "core.hooksPath=/dev/null"] };
    for attempt in 1.. {
        let mut command = caller.command("git");
        command.args(PLAIN).args(hooks).args(args.iter().map(|arg| os(arg))).current_dir(cwd);
        command.env("AGENT_TASK", "1").env("GIT_LITERAL_PATHSPECS", "1").env("GIT_OPTIONAL_LOCKS", "0");
        command.envs(env.iter().map(|(name, value)| (*name, os(value))));
        command.stdin(if given.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn()?;
        let pipe = child.stdin.take();
        // Written beside, or a long input and a long answer wait for each other.
        let run = std::thread::scope(|scope| {
            if let (Some(mut pipe), Some(given)) = (pipe, given) {
                scope.spawn(move || pipe.write_all(given));
            }
            child.wait_with_output()
        })?;
        stopped()?;
        // Another program that has the lock usually needs only a moment.
        if run.status.success() || attempt == 20 || !run.stderr.windows(10).any(|part| part == b"index.lock") {
            return Ok(run);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    unreachable!()
}

/// What git printed, without the last line end. Python's `git(..., cwd=cwd)`.
pub fn git(caller: &Caller, args: &[&str], cwd: &Path) -> Result<String> {
    let run = git_fine(caller, args, cwd)?;
    if !run.status.success() {
        let said = if run.stderr.is_empty() { &run.stdout } else { &run.stderr };
        return stop(format!("git {} failed: {}", args.first().copied().unwrap_or_default(), decode(said).trim()));
    }
    Ok(decode(&run.stdout).trim_end_matches('\n').to_string())
}

/// Python's `git(..., fine=True)`.
pub fn git_fine(caller: &Caller, args: &[&str], cwd: &Path) -> Result<Output> {
    git_with(caller, args, cwd, &[], None)
}

/// File names from a git command, whatever characters they hold. A rename counts as both names.
pub fn names(caller: &Caller, args: &[&str], cwd: &Path) -> Result<Vec<String>> {
    let Some((&command, rest)) = args.split_first() else { return Ok(Vec::new()) };
    let renames: &[&str] = if matches!(command, "diff" | "show") { &["--no-renames"] } else { &[] };
    let all = [&[command, "-z"], renames, rest].concat();
    Ok(git(caller, &all, cwd)?.split('\0').filter(|name| !name.trim_matches('\n').is_empty()).map(String::from).collect())
}

/// Files with unsaved changes, new ones included. `only`: the paths to look at.
pub fn dirty(caller: &Caller, path: &Path, only: &[&str]) -> Result<Vec<String>> {
    let args = [&["status", "--porcelain", "-z", "-uall", "--no-renames", "--"], only].concat();
    Ok(git(caller, &args, path)?.split('\0').filter(|entry| !entry.is_empty()).map(|entry| entry.get(3..).unwrap_or_default().to_string()).collect())
}

/// Where git keeps a file of this one folder.
pub fn git_file(caller: &Caller, path: &Path, name: &str) -> Result<PathBuf> {
    let link = path.join(".git");
    let shared = name.starts_with("hooks/"); // The settings may move those.
    if !shared && link.is_dir() {
        return Ok(link.join(name));
    }
    if !shared && link.is_file() {
        if let Some(to) = decode(&fs::read(&link)?).trim().strip_prefix("gitdir: ") {
            return Ok(path.join(self::path(to)).join(name));
        }
    }
    Ok(self::path(&git(caller, &["rev-parse", "--path-format=absolute", "--git-path", name], path)?))
}

/// How a printed git command begins.
pub fn git_in(path: &Path) -> String {
    format!("git -C {}", quote(&text(path)))
}

/// `shlex.quote`.
pub fn quote(word: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "@%_-+=:,./".contains(c);
    if !word.is_empty() && word.chars().all(safe) {
        word.into()
    } else {
        format!("'{}'", word.replace('\'', "'\"'\"'"))
    }
}

/// In hex, as `hashlib.sha1(..).hexdigest()`.
pub fn sha1(data: &[u8]) -> String {
    sha1_smol::Sha1::from(data).digest().to_string()
}

/// When a process began, in the words of `ps -o lstart=` in UTC. Empty when it has ended.
pub fn started(pid: i32) -> String {
    // What `ps` computes: the time of the boot, and the ticks from there to the start.
    let Ok(stat) = fs::read(format!("/proc/{pid}/stat")) else { return String::new() };
    let stat = String::from_utf8_lossy(&stat);
    let fields: Vec<&str> = stat.rsplit_once(')').map_or("", |(_, rest)| rest).split_ascii_whitespace().collect();
    // Z: ended, but the program that started it did not look yet.
    let (Some(&state), Some(ticks)) = (fields.first(), fields.get(19).and_then(|ticks| ticks.parse::<i64>().ok())) else { return String::new() };
    let boot = fs::read_to_string("/proc/stat").ok().and_then(|all| all.lines().find_map(|line| line.strip_prefix("btime ")?.trim().parse::<i64>().ok()));
    let (Some(boot), false) = (boot, state.starts_with('Z')) else { return String::new() };
    let at = boot + ticks / unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as i64;
    let (days, seconds) = (at.div_euclid(86400), at.rem_euclid(86400));
    let (year, month, day) = civil(days);
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][days.rem_euclid(7) as usize];
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(month - 1) as usize];
    format!("{weekday} {month} {day} {:02}:{:02}:{:02} {year}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |since| since.as_secs_f64())
}

pub fn ago(at: f64) -> String {
    let minutes = ((now() - at) / 60.0) as i64;
    if minutes < 120 {
        format!("{minutes} min")
    } else {
        format!("{} h", minutes / 60)
    }
}

/// On one line, at most `limit` characters (160 where Python says nothing).
pub fn short(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= limit {
        text
    } else {
        text.chars().take(limit - 1).chain(['…']).collect()
    }
}

/// The words as given, or from standard input for `-`.
pub fn words_from(caller: &Caller, value: &str) -> Result<String> {
    let given = if value == "-" {
        let mut bytes = Vec::new();
        (&caller.input).read_to_end(&mut bytes)?;
        decode(&bytes)
    } else {
        value.to_string()
    };
    match given.trim() {
        "" => stop("Say it in words, in quotes behind the command."),
        words => Ok(words.to_string()),
    }
}

/// `name = value` lines. Only known names with values of the right type.
pub fn parse_config(text: &str) -> Result<Map<String, Value>> {
    let mut found = Map::new();
    let defaults = Config::default();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = line.split_once('=').unwrap_or((line, ""));
        let (name, value) = (name.trim(), value.trim());
        let value = match value {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => literal(&mut value.chars().peekable(), true),
        };
        match value.filter(|value| defaults.takes(name, value)) {
            Some(value) => {
                found.insert(name.to_string(), value);
            }
            None => {
                let known = "check, daily, workers, timeout_minutes, direct, seen, queue, cache_gb, main";
                return stop(format!("{CONFIG} line {} is wrong: {line}\nIt knows: {known}", number + 1));
            }
        }
    }
    Ok(found)
}

pub fn read_config(file: &Path) -> Result<Map<String, Value>> {
    if file.is_file() {
        parse_config(&decode(&fs::read(file)?))
    } else {
        Ok(Map::new())
    }
}

/// The settings, defaults filled in.
#[derive(Clone, Debug)]
pub struct Config {
    pub check: String,
    pub daily: String,
    pub workers: i64,
    pub timeout_minutes: i64,
    pub direct: Vec<String>,
    pub seen: Vec<String>,
    pub queue: bool,
    pub cache_gb: i64,
    pub main: String,
}

impl Default for Config {
    fn default() -> Config {
        Config { check: String::new(), daily: String::new(), workers: 4, timeout_minutes: 30, direct: Vec::new(), seen: Vec::new(), queue: false, cache_gb: 10, main: String::new() }
    }
}

impl Config {
    /// Whether the value is of the type this name has.
    fn takes(&self, name: &str, value: &Value) -> bool {
        match name {
            "check" | "daily" | "main" => value.is_string(),
            "workers" | "timeout_minutes" | "cache_gb" => value.is_i64(),
            "direct" | "seen" => value.is_array(),
            "queue" => value.is_boolean(),
            _ => false,
        }
    }

    /// `{**config, **found}` with what `parse_config` found.
    pub fn with(self, found: &Map<String, Value>) -> Config {
        let words = |key: &str, old: Vec<String>| match found.get(key).and_then(Value::as_array) {
        Some(list) => list.iter().map(|each| each.as_str().map_or_else(|| each.to_string(), String::from)).collect(),
        None => old,
    };
    let string = |key: &str, old: String| found.get(key).and_then(Value::as_str).map_or(old, String::from);
    let number = |key: &str, old: i64| found.get(key).and_then(Value::as_i64).unwrap_or(old);
    Config {
        check: string("check", self.check),
        daily: string("daily", self.daily),
        workers: number("workers", self.workers),
        timeout_minutes: number("timeout_minutes", self.timeout_minutes),
        direct: words("direct", self.direct),
        seen: words("seen", self.seen),
        queue: found.get("queue").and_then(Value::as_bool).unwrap_or(self.queue),
        cache_gb: number("cache_gb", self.cache_gb),
        main: string("main", self.main),
    }
    }
}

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
        let done = what(&mut book)?;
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
        let mut book = json!({"next": 1, "paused": "", "tasks": [], "events": [], "known": {}});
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

    fn save(&self, book: &mut Value) -> Result<()> {
        if let Some(events) = book.get_mut("events").and_then(Value::as_array_mut) {
            events.drain(..events.len().saturating_sub(400));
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

// ---------------------------------------------------------------- tasks
// `book` is the list. A function that changes a task takes `book` and the task's id, or a task borrowed from
// nothing else. Python often passes both a task and the book it is in: give a clone of the task where it is
// only read, and write changes with `find_mut`.

/// The task by its number. A worker may add the try, as in 3.2.
pub fn find(book: &Value, key: impl Display) -> Result<&Value> {
    let at = position(book, &key.to_string())?;
    Ok(&book["tasks"][at])
}

pub fn find_mut(book: &mut Value, key: impl Display) -> Result<&mut Value> {
    let at = position(book, &key.to_string())?;
    Ok(&mut book["tasks"][at])
}

fn position(book: &Value, key: &str) -> Result<usize> {
    let key = key.trim_start_matches(['#', 'T', 't']).split('.').next().unwrap_or_default();
    match book.list("tasks").iter().position(|task| task.text("id") == key) {
        Some(at) => Ok(at),
        None => stop(format!("There is no task {key}. See `agent task show`.")),
    }
}

/// Whether it is no longer the try that was seen: dropped, corrected, or begun anew.
pub fn moved_on(book: &Value, task: &Value) -> Result<bool> {
    let own = find(book, task.id())?;
    Ok(own.str("state") != task.str("state") || own.list("tries").len() != task.list("tries").len())
}

/// `more` is an object: further fields, or other values for these.
pub fn new_task<'a>(book: &'a mut Value, words: &str, proof: &str, top: bool, more: Value) -> &'a mut Value {
    let mut task = json!({"id": book["next"], "words": [words], "state": "open", "proof": proof, "changed_proof": [], "issues": [],
        "tries": [], "needs": [], "slot": null, "before": null, "after": null, "landed": [], "added": now()});
    merge(&mut task, more);
    book["next"] = (book.int("next") + 1).into();
    let tasks = book.list_mut("tasks");
    let at = if top { 0 } else { tasks.len() };
    tasks.insert(at, task);
    &mut tasks[at]
}

pub fn first_in_line(book: &mut Value, id: i64) {
    let tasks = book.list_mut("tasks");
    if let Some(at) = tasks.iter().position(|task| task.id() == id) {
        tasks[..=at].rotate_right(1);
    }
}

/// The parts of the project and their rules, as the research of a new one wrote them.
pub const PAGE: &str = "ARCHITECTURE.md";

pub fn follow() -> String {
    format!("{PAGE} says the parts of the project, what each may use of the others, where new things go and how long a small change may take.")
}

/// The open research of a new project, when this task writes code and so waits for it.
pub fn research_first(book: &Value, task: &Value) -> Result<Option<i64>> {
    let open = book.list("tasks").iter().find(|each| each.str("fault") == "new project" && !matches!(each.str("state"), "accepted" | "dropped"));
    let Some(research) = open else { return Ok(None) };
    let writes = !repairing(book, task) && super::workflows::flow(task).result != "words" && !matches!(super::workflows::kind(task).as_str(), "text" | "art");
    Ok(writes.then(|| research.id()))
}

/// The plan that added this task, while it is not accepted. Most plans are sent back, so work begun before that is often thrown away.
/// A dropped plan holds nothing back: the lead hears which tasks it left.
pub fn unjudged_plan(book: &Value, task: &Value) -> Result<Option<i64>> {
    if !task.is("planned_by") {
        return Ok(None);
    }
    let plan = task.int("planned_by");
    Ok((!matches!(find(book, plan)?.str("state"), "accepted" | "dropped")).then_some(plan))
}

/// The unfinished tasks that must come before this one: its parts, those the manager put before it, and the plan that added it.
/// A repair of the way of working waits for its parts alone, as all other work meets its fault until it is done.
pub fn waits_for(book: &Value, task: &Value) -> Result<Vec<i64>> {
    let fault = task.is("fault");
    let mut before: Vec<i64> = Vec::new();
    if !fault {
        before.extend(unjudged_plan(book, task)?);
        before.extend(task.list("behind").iter().filter_map(Value::as_i64));
        before.extend(super::real::proves(book, task)?);
        before.extend(research_first(book, task)?);
    }
    let mut found: Vec<i64> = Vec::new();
    for each in task.list("needs").iter().filter_map(Value::as_i64).chain(before) {
        if !found.contains(&each) {
            found.push(each);
        }
    }
    let mut waits = Vec::new();
    for each in found {
        if !matches!(find(book, each)?.str("state"), "accepted" | "dropped") {
            waits.push(each);
        }
    }
    Ok(waits)
}

pub fn failures(task: &Value) -> Vec<&str> {
    task.list("tries").iter().map(|each| each.str("failed")).filter(|why| !why.is_empty()).collect()
}

/// `more` is an object with the event's other fields.
pub fn event(book: &mut Value, kind: &str, more: Value) {
    let mut event = json!({"at": now(), "kind": kind});
    merge(&mut event, more);
    book.list_mut("events").push(event);
}

/// This agent's own ID where the app gives one.
pub fn me(caller: &Caller, book: &Value) -> String {
    let thread = if book.is("shared") { "" } else { caller.var("T3CODE_THREAD_ID") };
    match caller.var("AGENT_ID") {
        "" => thread.to_string(),
        agent => format!("{thread}:{agent}"),
    }
}

/// The files in which the app of this agent keeps what it says and does, the last one written in front.
pub fn notes(caller: &Caller) -> Vec<PathBuf> {
    let agent = caller.var("AGENT_ID"); // A subagent has a file of its own, and only that one says what it did.
    let mut found = Vec::new();
    for (variable, claude) in [("CLAUDE_CODE_SESSION_ID", true), ("CODEX_THREAD_ID", false)] {
        let key = caller.var(variable);
        if key.chars().count() < 8 || !key.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
            continue;
        }
        let places = match (claude, agent) {
            (false, _) => vec![format!(".codex/sessions/*/*/*/*{key}.jsonl")],
            (true, "") => vec![format!(".claude/projects/*/{key}.jsonl"), format!(".claude/projects/*/{key}/subagents/*.jsonl")],
            (true, _) => vec![format!(".claude/projects/*/{key}/subagents/agent-{agent}.jsonl")],
        };
        for place in places {
            found.extend(matching(&caller.home(), &place));
        }
    }
    let mut dated = Vec::new();
    for file in found {
        let Ok(changed) = fs::metadata(&file).and_then(|meta| meta.modified()) else { return Vec::new() };
        dated.push((changed, file));
    }
    dated.sort_by(|one, other| other.0.cmp(&one.0));
    dated.into_iter().map(|(_, file)| file).collect()
}

pub fn model(caller: &Caller) -> String {
    let Some(said) = notes(caller).first().and_then(|file| fs::read(file).ok()) else { return String::new() };
    let mark = b"\"model\":\"";
    for at in memchr::memmem::rfind_iter(&said, mark) {
        let rest = &said[at + mark.len()..];
        if let Some(end) = memchr::memchr(b'"', rest) {
            if rest.first().is_some_and(u8::is_ascii_lowercase) {
                return decode(&rest[..end]);
            }
        }
    }
    String::new()
}

/// The pictures that both judges accepted last.
pub fn beside(book: &Value, task: &Value) -> Vec<String> {
    book.list("standard")
        .iter()
        .filter(|pair| pair.get(0) != task.get("id"))
        .filter_map(|pair| pair.get(1)?.as_str())
        .filter(|picture| path(picture).exists())
        .map(String::from)
        .collect()
}

/// Those of these pictures that this agent did not open since then. None when nobody can know.
pub fn unopened(caller: &Caller, pictures: &[String], since: f64) -> Option<Vec<String>> {
    let pattern = |picture: &String| {
        let name = path(picture).file_name().unwrap_or_default().as_bytes().iter().map(|b| format!("\\x{b:02x}")).collect::<String>();
        regex::bytes::Regex::new(&format!("(?-u)path\\W{{1,6}}[^\"\\\\]*{name}")).ok()
    };
    let mut wanted: Vec<_> = pictures.iter().map(|picture| (picture, pattern(picture))).collect();
    let files = if wanted.is_empty() { Vec::new() } else { notes(caller) };
    let stamp = regex::bytes::Regex::new("(?-u)\"timestamp\": ?\"(\\d+)-(\\d+)-(\\d+)T(\\d+):(\\d+):(\\d+)").ok()?;
    'files: for file in &files {
        let Ok(file) = File::open(file) else { break };
        let mut lines = std::io::BufReader::new(file);
        let mut line = Vec::new();
        loop {
            line.clear();
            match std::io::BufRead::read_until(&mut lines, b'\n', &mut line) {
                Ok(0) => break,
                Err(_) => break 'files,
                Ok(_) => {}
            }
            if memchr::memmem::find(&line, b"path").is_none() {
                continue;
            }
            let Some(when) = stamp.captures(&line) else { continue };
            let part = |at: usize| std::str::from_utf8(&when[at]).ok().and_then(|part| part.parse::<i64>().ok()).unwrap_or(0);
            let at = days(part(1), part(2), part(3)) * 86400 + part(4) * 3600 + part(5) * 60 + part(6);
            if (at + 1) as f64 >= since {
                wanted.retain(|(_, name)| !name.as_ref().is_some_and(|name| name.is_match(&line)));
            }
        }
    }
    (!files.is_empty()).then(|| wanted.into_iter().map(|(picture, _)| picture.clone()).collect())
}

pub fn repairing(book: &Value, task: &Value) -> bool {
    task.is("fault")
        || book.list("tasks").iter().any(|each| {
            each.list("needs").iter().any(|need| need.as_i64() == Some(task.id())) && !matches!(each.str("state"), "accepted" | "dropped") && repairing(book, each)
        })
}

/// The open task that repairs this fault in the way of working, made or reopened when there is none.
pub fn fault_task<'a>(book: &'a mut Value, name: &str, text: &str) -> &'a mut Value {
    let mut text = text.to_string();
    // A check is one command with one time, so which part of it is slow only a look can tell.
    if name == "slow check" {
        text += "\nLead, before anyone starts it: find out from the times in .git/agent/logs whether building or testing takes it. Testing? Then `agent task drop` this one, \
                 and add a speed task for the tests. Building? Then this task makes the quick build quick: only what changed is built again, code split into parts that build \
                 by themselves, one cache for all copies, a quick linker, no optimizing, tools started once. Its proof: the time of the same small change, before and after.";
    }
    let text = text.as_str();
    let Some(at) = book.list("tasks").iter().rposition(|task| task.str("fault") == name) else {
        let words = format!("Fix the way of working: {text}\nChange the cause, not the symptom. Never loosen a check to get past it. Is `agent` itself at fault? Then ask the user.");
        return new_task(book, &words, "", true, json!({"fault": name}));
    };
    let task = &mut book["tasks"][at];
    if !matches!(task.str("state"), "accepted" | "dropped") {
        return &mut book["tasks"][at];
    }
    let words = task.list_mut("words");
    words.truncate(1);
    words.push(format!("It came back: {text}").into());
    // Back within a day: that repair did not work, and counts as a failed try. The daily check always comes back.
    let mut tries: Vec<Value> = Vec::new();
    if name != "daily" && now() - task.num("closed") < DAY {
        tries = task.list("tries").iter().filter(|each| each.is("back")).cloned().collect();
        tries.push(json!({"who": "", "at": now(), "why": "", "back": true, "failed": format!("accepted, but it came back: {}", short(text, 160))}));
    }
    // A new round. What proved the last one says nothing about this one.
    merge(task, json!({"state": "open", "added": now(), "told": false, "judged": 0, "proof": "", "before": null, "after": null, "landed": [], "tries": tries,
        "issues": [], "still": [], "changed_proof": [], "message": "", "restarted": 0, "looked": null}));
    let id = task.id();
    first_in_line(book, id);
    &mut book["tasks"][0]
}

// ---------------------------------------------------------------- what the above stands on

/// `task.update(more)`
fn merge(into: &mut Value, more: Value) {
    if let (Value::Object(into), Value::Object(more)) = (into, more) {
        into.extend(more);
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

/// Days since 1970 and back, in the calendar of today.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let day = z - era * 146097;
    let year = (day - day / 1460 + day / 36524 - day / 146096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let (day, month) = (of_year - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    (year + era * 400 + i64::from(month <= 2), month, day)
}

pub fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719468
}

/// The files that fit a pattern of names, each with at most one `*`.
fn matching(folder: &Path, pattern: &str) -> Vec<PathBuf> {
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
        let mut waits = [ready.as_raw_fd(), super::signal_fd()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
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

/// One Python literal: a string, a whole number, True, False or a list of these. A comment may follow.
fn literal(at: &mut std::iter::Peekable<std::str::Chars>, last: bool) -> Option<Value> {
    fn space(at: &mut std::iter::Peekable<std::str::Chars>) {
        while at.next_if(|c| c.is_whitespace()).is_some() {}
    }
    space(at);
    let found = match *at.peek()? {
        '[' => {
            at.next();
            let mut list = Vec::new();
            loop {
                space(at);
                if at.next_if_eq(&']').is_some() {
                    break;
                }
                list.push(literal(at, false)?);
                space(at);
                if at.next_if_eq(&',').is_none() {
                    at.next_if_eq(&']')?;
                    break;
                }
            }
            Value::Array(list)
        }
        '"' | '\'' => {
            let mut words = String::new();
            // Strings side by side are one.
            while let Some(quote) = at.next_if(|&c| c == '"' || c == '\'') {
                loop {
                    match at.next()? {
                        c if c == quote => break,
                        '\\' => match at.next()? {
                            'n' => words.push('\n'),
                            't' => words.push('\t'),
                            'r' => words.push('\r'),
                            c @ ('\\' | '"' | '\'') => words.push(c),
                            c => words.extend(['\\', c]),
                        },
                        c => words.push(c),
                    }
                }
                space(at);
            }
            Value::String(words)
        }
        _ => {
            let mut word = String::new();
            while let Some(c) = at.next_if(|&c| c.is_alphanumeric() || "_+-.".contains(c)) {
                word.push(c);
            }
            match word.as_str() {
                "True" => Value::Bool(true),
                "False" => Value::Bool(false),
                _ => Value::from(word.replace('_', "").parse::<i64>().ok()?),
            }
        }
    };
    space(at);
    (!last || matches!(at.peek(), None | Some('#'))).then_some(found)
}

/// The list from the file's bytes. None when it is damaged.
fn parse_list(bytes: Vec<u8>, lean: bool) -> Option<Map<String, Value>> {
    let mut list = String::from_utf8(bytes).ok()?;
    if list.contains("\\udc") {
        list = own_escapes(&list);
    }
    if !lean {
        return serde_json::from_str(&list).ok();
    }
    let mut reader = serde_json::Deserializer::from_str(&list);
    let found = Lean::List.deserialize(&mut reader).ok()?;
    reader.end().ok()?;
    match found {
        Value::Object(found) => Some(found),
        _ => None,
    }
}

/// Reads the list and passes over what `glance` leaves out.
#[derive(Clone, Copy)]
enum Lean {
    List,
    Tasks,
    Task,
}

impl<'de> DeserializeSeed<'de> for Lean {
    type Value = Value;
    fn deserialize<D: Deserializer<'de>>(self, from: D) -> std::result::Result<Value, D::Error> {
        match self {
            Lean::Tasks => from.deserialize_seq(self),
            _ => from.deserialize_map(self),
        }
    }
}

impl<'de> Visitor<'de> for Lean {
    type Value = Value;
    fn expecting(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
        out.write_str("the list of tasks")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Value, A::Error> {
        let mut found = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            match (self, key.as_str()) {
                (Lean::List, "events" | "known") | (Lean::Task, "live" | "live_now") => {
                    map.next_value::<IgnoredAny>()?;
                }
                (Lean::List, "tasks") => {
                    let tasks = map.next_value_seed(Lean::Tasks)?;
                    found.insert(key, tasks);
                }
                _ => {
                    let value = map.next_value()?;
                    found.insert(key, value);
                }
            }
        }
        Ok(Value::Object(found))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> std::result::Result<Value, A::Error> {
        let mut found = Vec::new();
        while let Some(task) = list.next_element_seed(Lean::Task)? {
            found.push(task);
        }
        Ok(Value::Array(found))
    }
}

/// Python writes a byte that is not UTF-8 as half a pair, which serde refuses. It becomes its character here.
fn own_escapes(list: &str) -> String {
    let mut out = String::with_capacity(list.len());
    let (mut rest, mut first_half) = (list, false);
    while let Some(at) = rest.find('\\') {
        first_half &= at == 0;
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let code = rest.get(1..6).and_then(|escape| u32::from_str_radix(escape.strip_prefix('u')?, 16).ok());
        let length = if code.is_some() { 6 } else { 1 + rest[1..].chars().next().map_or(0, char::len_utf8) };
        match code {
            Some(code @ 0xDC80..=0xDCFF) if !first_half => out.extend(char::from_u32(ESCAPED + code - 0xDC00)),
            _ => out.push_str(&rest[..length]),
        }
        first_half = matches!(code, Some(0xD800..=0xDBFF));
        rest = &rest[length..];
    }
    out.push_str(rest);
    out
}

/// As Python's `json.dump(book, indent=1)` writes it: ASCII only.
pub fn list_bytes(book: &Value) -> Result<Vec<u8>> {
    let mut pretty = Vec::new();
    let format = serde_json::ser::PrettyFormatter::with_indent(b" ");
    serde::Serialize::serialize(book, &mut serde_json::Serializer::with_formatter(&mut pretty, format))?;
    Ok(ascii(&String::from_utf8_lossy(&pretty)).into_bytes())
}

/// JSON with all beyond ASCII escaped. Such characters are only ever inside strings.
pub fn ascii(json: &str) -> String {
    let mut out = String::with_capacity(json.len() + json.len() / 8);
    let mut from = 0;
    for (at, c) in json.char_indices().filter(|&(_, c)| c >= '\x7f') {
        out.push_str(&json[from..at]);
        from = at + c.len_utf8();
        match escaped(c) {
            Some(b) => out.push_str(&format!("\\udc{b:02x}")),
            None => c.encode_utf16(&mut [0; 2]).iter().for_each(|unit| out.push_str(&format!("\\u{unit:04x}"))),
        }
    }
    out.push_str(&json[from..]);
    out
}
