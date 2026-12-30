//! The repository, its settings, and the list of tasks on disk.
//!
//! The list and each task are `serde_json::Value`, keys in their order, so that what nobody here knows
//! stays. Read fields with `Fields`, write them as `task["state"] = "open".into()`.
//! To take a field away use `shift_remove`, which keeps the order.

use serde_json::{json, Map, Value};
use std::cell::{Cell, Ref, RefCell};
use std::fmt::Display;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{stop, Caller, Result};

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
    todo!()
}

/// What git printed, without the last line end. Python's `git(..., cwd=cwd)`.
pub fn git(caller: &Caller, args: &[&str], cwd: &Path) -> Result<String> {
    todo!()
}

/// Python's `git(..., fine=True)`.
pub fn git_fine(caller: &Caller, args: &[&str], cwd: &Path) -> Result<Output> {
    git_with(caller, args, cwd, &[], None)
}

/// File names from a git command, whatever characters they hold. A rename counts as both names.
pub fn names(caller: &Caller, args: &[&str], cwd: &Path) -> Result<Vec<String>> {
    todo!()
}

/// Files with unsaved changes, new ones included. `only`: the paths to look at.
pub fn dirty(caller: &Caller, path: &Path, only: &[&str]) -> Result<Vec<String>> {
    todo!()
}

/// Where git keeps a file of this one folder.
pub fn git_file(caller: &Caller, path: &Path, name: &str) -> Result<PathBuf> {
    todo!()
}

/// How a printed git command begins.
pub fn git_in(path: &Path) -> String {
    format!("git -C {}", quote(&path.to_string_lossy()))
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
    todo!()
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
    todo!()
}

/// `name = value` lines. Only known names with values of the right type.
pub fn parse_config(text: &str) -> Result<Map<String, Value>> {
    todo!()
}

pub fn read_config(file: &Path) -> Result<Map<String, Value>> {
    todo!()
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
    /// `{**config, **found}` with what `parse_config` found.
    pub fn with(self, found: &Map<String, Value>) -> Config {
        todo!()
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
        todo!()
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
        todo!()
    }

    /// (folder, branch) of each worktree.
    pub fn trees(&self) -> Result<Vec<(PathBuf, String)>> {
        todo!()
    }

    /// The branch that a half-done rebase or bisect in this folder will move or return to.
    pub fn busy_with(&self, path: &Path) -> String {
        todo!()
    }

    pub fn main_branch(&self) -> Result<String> {
        todo!()
    }

    pub fn settings(&self) -> Result<Config> {
        todo!()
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
        todo!()
    }

    pub fn is_free(&self, name: &str) -> bool {
        todo!()
    }

    /// Whether this file is something to look at, by the project's own list.
    pub fn people_see(&self, name: &str) -> bool {
        todo!()
    }

    pub fn finishing(&self, task: &Value) -> bool {
        todo!()
    }

    /// Python's `with repo.book() as book:`. Lock, read once, run, and when it worked and something changed,
    /// write once, on disk before this returns. After an error nothing is saved. Say nothing to the caller inside.
    /// It does not nest (that is a fault, not a deadlock): pass `book` down instead.
    pub fn change<T>(&self, what: impl FnOnce(&mut Value) -> Result<T>) -> Result<T> {
        todo!()
    }

    /// The list, only to look at.
    pub fn read(&self) -> Result<Value> {
        todo!()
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
    todo!()
}

pub fn first_in_line(book: &mut Value, id: i64) {
    todo!()
}

/// The unfinished tasks that must come before this one.
pub fn waits_for(book: &Value, task: &Value) -> Result<Vec<i64>> {
    todo!()
}

pub fn failures(task: &Value) -> Vec<&str> {
    task.list("tries").iter().map(|each| each.str("failed")).filter(|why| !why.is_empty()).collect()
}

/// `more` is an object with the event's other fields.
pub fn event(book: &mut Value, kind: &str, more: Value) {
    todo!()
}

/// This agent's own ID where the app gives one.
pub fn me(caller: &Caller, book: &Value) -> String {
    todo!()
}

/// The files in which the app of this agent keeps what it says and does, the last one written in front.
pub fn notes(caller: &Caller) -> Vec<PathBuf> {
    todo!()
}

pub fn model(caller: &Caller) -> String {
    todo!()
}

/// The pictures that both judges accepted last.
pub fn beside(book: &Value, task: &Value) -> Vec<String> {
    todo!()
}

/// Those of these pictures that this agent did not open since then. None when nobody can know.
pub fn unopened(caller: &Caller, pictures: &[String], since: f64) -> Option<Vec<String>> {
    todo!()
}

pub fn repairing(book: &Value, task: &Value) -> bool {
    todo!()
}

/// The open task that repairs this fault in the way of working, made or reopened when there is none.
pub fn fault_task<'a>(book: &'a mut Value, name: &str, text: &str) -> &'a mut Value {
    todo!()
}
