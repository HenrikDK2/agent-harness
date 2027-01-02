//! `agent task`: get work done without supervision, in any language.
//!
//!   repo      the repository, its settings and the list of tasks
//!   outlive   proofs that go on without the worker
//!   usage     what each provider has left
//!   copies    the workers' copies of the code and their branches
//!   checks    the project's check and the proofs
//!   landing   bringing finished work to main
//!   worker, judge, manager    the commands of each role
//!   setup, results            first use, and the page with pictures

// Until all parts are joined, much here has no caller yet.


use serde_json::Value;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, AsRawFd, IntoRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};

use crate::repo::Repo;
use crate::refactor;
use crate::{add, builder, control, done, give_back, judge, kept, measure, open, own, problems, proof, real, repo, screen, setup, show, start, unjudged, usage, wishes, wrap};

pub const USAGE: &str = r#"agent task                                 what to do now. Always start here
agent task add "WISH" ["WISH"...] --as KIND [--brief "MORE"] [--photo URL | --like PICTURE] [--proof "CMD"] [--before ID] [--steps] [--top] [--new] [--apart] [--name "SHORT"]   in the user's words; --like: only a picture that the user wants matched
agent task as KIND ID... [--photo URL | --like PICTURE] [--flat] [--from STAGE] [--apart]  how it is worked on and judged. Without a kind: the list of them
agent task name ID "2-5 WORDS" [ID "..."]   what each is about, as its thread is called
agent task brief ID "GOAL, PARTS, NOW, GOOD, KEEP"   (speed: also PATH) what the worker needs to do it in depth. The user's words stay as they are
agent task start ID [--why "NEW APPROACH"] get a task and your own copy of the code
agent task proof ID ["CMD"]                show how it is now, before you change and as you go
agent task done ID "WHAT CHANGED" [FILE...] [--others] [--left ID "WHY"]   check it and put it on main; runs the proof once more
agent task judge [ID yes|no "ISSUE"... --worst "WEAKEST THING IN THE PICTURE" --closer "WHAT IS BETTER" --checked "WHAT YOU LOOKED AT"]   --checked: pictures, or a change it cannot see you open. An answer, with yes: --fix "WRONG | RIGHT | SOURCE"
agent task judges [off "USER'S WORDS" | on]  off: what is handed in and passes the check counts, unseen. Alone: the faults known of it
agent task told [ID...] [--add all|1,2]    you told the user about it. --add: these finds of an answer become tasks
agent task reported                        you told the user of the harness's problems
agent task stuck ID "WHY" [--ended]        give up this try. Your work is kept. --ended: its worker is gone
agent task ask ID "QUESTION" [--only WHY]  the manager decides. --only: the user must: login, money, publish, delete, files
agent task tell ID "USER'S WORDS" [--enough]   an answer, a correction, or "still wrong". --enough: online as it is
agent task after ID [OTHER...] [--needs "WHAT IT USES OF THEM, OR THE USER'S WORDS"]   offer it after those. Only with --needs does it wait for them. Without others: neither
agent task own ID LIST [--with ID...]      its `done` takes these live files as they stand, though they changed before it began. LIST: a file, each line `git hash-object PATH`, a space, PATH
agent task drop ID "USER'S WORDS"          the user no longer wants it
agent task open "USER'S WORDS" -- COMMAND... open for the user what they asked for, with the screen. Only the lead
agent task pause "USER'S WORDS"            "stop", "pause": ends ALL running work at once
agent task pause "USER'S WORDS" --finish [ID...]   "finish what you have", "no new tasks": stops nothing
agent task pause "USER'S WORDS" --these ID...      one goal first: only these, what they need and what is at work now go on. All else waits
agent task resume                          offer everything again
agent task goal ["USER'S WORDS" | --reached] what the user wants in the end. Work goes on until then
agent task always ["USER'S WORDS" | NUMBER] [--for all-work|looked-at-work|manager-only] [--drop N]   how the user always wants it done
agent task feel PICTURE|FOLDER...          the user wants only its mood, so nobody gets it as something to match
agent task wait                            ends when the builder has something for the manager. Run it in the background
agent task group ID ID... [--name "WORDS"]   group tasks; group off ID dissolves it
agent task show [ID]                       the list, or everything about one task
agent task help                              the lead's full text and the ALWAYS list again
agent task speed "COMMAND"|none [--limit N]  refactor: how speed is measured, and the lines a file may have
agent task skip PATH "REASON"                refactor: leave a file or folder out
agent task push [yes|no]                     refactor on a throwaway machine: the user's answer, or push now
agent task init [--shared] [--main BRANCH] set up this repository. --shared: all agents here have the same ID. --main: where work goes
agent task wrap-up ["USER'S WORDS"] [--mine|--theirs "THEIR WORDS"]   only when the user asks: save all to origin, clean up, prove it (skill wrap-up)
agent task wrap-up save [PATH|BRANCH|COMMIT...] [--from "WHERE"] | clean [--yes "THEIR WORDS" [NAME...] [--group G]] | proof
Use - as the words to read them from standard input."#;

/// Whoever asks. Nothing else about them is read from this process: the daemon's own would be wrong.
pub struct Caller {
    pub folder: PathBuf,
    pub env: Vec<(OsString, OsString)>,
    /// Their process, for what depends on where it runs (its cgroup).
    pub pid: i32,
    /// `agent` itself, to start again.
    pub program: PathBuf,
    pub input: File,
    pub output: File,
    pub errors: File,
}

impl Caller {
    /// For a process that has taken the caller's place: without a daemon, or a forked child of it.
    pub fn own() -> io::Result<Caller> {
        let file = |fd: std::os::fd::BorrowedFd| fd.try_clone_to_owned().map(File::from);
        Ok(Caller {
            folder: std::env::current_dir()?,
            env: std::env::vars_os().collect(),
            pid: std::process::id() as i32,
            program: std::env::current_exe()?,
            input: file(io::stdin().as_fd())?,
            output: file(io::stdout().as_fd())?,
            errors: file(io::stderr().as_fd())?,
        })
    }

    /// The same caller, as if it stood in this folder.
    pub(crate) fn in_folder(&self, folder: &std::path::Path) -> io::Result<Caller> {
        Ok(Caller {
            folder: folder.to_path_buf(),
            env: self.env.clone(),
            pid: self.pid,
            program: self.program.clone(),
            input: self.input.try_clone()?,
            output: self.output.try_clone()?,
            errors: self.errors.try_clone()?,
        })
    }

    pub fn var_os(&self, name: &str) -> Option<&OsStr> {
        self.env.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_os_str())
    }

    /// Empty when unset.
    pub fn var(&self, name: &str) -> &str {
        self.var_os(name).and_then(OsStr::to_str).unwrap_or("")
    }

    pub fn home(&self) -> PathBuf {
        PathBuf::from(self.var_os("HOME").unwrap_or_default())
    }

    /// A name as the caller means it.
    pub fn path(&self, name: impl AsRef<Path>) -> PathBuf {
        self.folder.join(name)
    }

    /// A program started as the caller would start it.
    pub fn command(&self, program: impl AsRef<OsStr>) -> std::process::Command {
        let mut command = std::process::Command::new(program);
        command.env_clear().envs(self.env.iter().map(|(name, value)| (name, value))).current_dir(&self.folder);
        command
    }

    /// `print`. A caller that has gone is no fault.
    pub fn say(&self, text: impl AsRef<str>) {
        let _ = (&self.output).write_all(format!("{}\n", repo::shown(text.as_ref())).as_bytes());
    }

    /// `print(..., file=sys.stderr)`.
    pub fn warn(&self, text: impl AsRef<str>) {
        let _ = (&self.errors).write_all(format!("{}\n", repo::shown(text.as_ref())).as_bytes());
    }
}

/// What a check wants done once the worker's copy is as it was before it.
#[derive(Debug)]
pub struct Later {
    pub task: Value,
    pub fault: String,
    pub text: String,
}

#[derive(Debug)]
pub enum Error {
    /// A refusal. The text says what to do instead.
    Stop(String),
    Later(Box<Later>),
    /// The computer refuses, or something unexpected.
    Fault(String),
    /// All is said: only end with this code (`sys.exit`).
    Exit(i32),
    /// Ended by this signal. See `stopped`.
    Stopped(i32),
}

pub type Result<T> = std::result::Result<T, Error>;

/// `raise Stop(text)` is `return stop(text)`.
pub fn stop<T>(text: impl Into<String>) -> Result<T> {
    Err(Error::Stop(text.into()))
}

impl From<io::Error> for Error {
    fn from(why: io::Error) -> Error {
        Error::Fault(why.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(why: serde_json::Error) -> Error {
        Error::Fault(why.to_string())
    }
}

/// What `agent task` says when a signal ended it. In the builder's log it says that the end was wanted.
pub const STOPPED: &str = "agent task: stopped from outside.";

/// The only place that turns a result into words and an exit code.
pub fn report(caller: &Caller, result: Result<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(Error::Stop(why)) => {
            caller.warn(format!("agent task: {why}"));
            1
        }
        Err(Error::Later(why)) => {
            caller.warn(format!("agent task: {}", why.text));
            1
        }
        Err(Error::Fault(why)) => {
            caller.warn(format!("agent task: {why}\nThe computer refuses this: no permission, or a full disk. Nothing you can fix with another command. Tell the user."));
            1
        }
        Err(Error::Exit(code)) => code,
        Err(Error::Stopped(number)) => {
            caller.warn(format!("{STOPPED} Your work is kept. Run `agent task` in your copy: it says whether the task is still yours."));
            128 + number
        }
    }
}

// Rust runs no cleanup when a signal ends the process. So SIGTERM and SIGHUP are only noted here, and
// whoever waits also polls `signal_fd`, then returns `stopped()?`, which cleans up on the way out. It says so
// once, like Python's exception: what cleans up runs git too, and must not be stopped by the same signal.
static SIGNAL: AtomicI32 = AtomicI32::new(0);
static SIGNAL_PIPE: [AtomicI32; 2] = [AtomicI32::new(-1), AtomicI32::new(-1)];

extern "C" fn signalled(number: libc::c_int) {
    SIGNAL.store(number, Ordering::SeqCst);
    unsafe { libc::write(SIGNAL_PIPE[1].load(Ordering::SeqCst), b"!".as_ptr().cast(), 1) };
}

fn catch_signals() -> io::Result<()> {
    let (read, write) = io::pipe()?;
    SIGNAL_PIPE[0].store(read.into_raw_fd(), Ordering::SeqCst);
    SIGNAL_PIPE[1].store(write.as_raw_fd(), Ordering::SeqCst);
    let _ = write.into_raw_fd();
    for number in [libc::SIGTERM, libc::SIGHUP] {
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = signalled as extern "C" fn(libc::c_int) as usize;
            libc::sigaction(number, &action, std::ptr::null_mut());
        }
    }
    Ok(())
}

/// Readable once a signal asked to stop. Poll it beside what you wait for.
pub fn signal_fd() -> RawFd {
    SIGNAL_PIPE[0].load(Ordering::SeqCst)
}

pub fn stopped() -> Result<()> {
    match SIGNAL.swap(0, Ordering::SeqCst) {
        0 => Ok(()),
        number => {
            let mut bytes = [0u8; 16];
            unsafe { libc::read(signal_fd(), bytes.as_mut_ptr().cast(), bytes.len()) };
            Err(Error::Stopped(number))
        }
    }
}

/// Python's `finally` after a signal: what has to be put right still runs git and writes the list. The signal counts
/// again afterwards.
pub fn cleaning<T>(what: impl FnOnce() -> Result<T>) -> Result<T> {
    let number = SIGNAL.swap(0, Ordering::SeqCst);
    let mut byte = 0u8;
    if number != 0 {
        unsafe { libc::read(signal_fd(), (&raw mut byte).cast(), 1) };
    }
    let done = what();
    if number != 0 {
        signalled(number);
    }
    done
}

/// The words of one command. What was not given is empty.
#[derive(Debug, Default)]
pub struct Args {
    pub name: String,
    pub id: String,
    pub ids: Vec<String>,
    /// `add` takes many. Every other command at most one: `text()`.
    pub words: Vec<String>,
    pub kind: Option<String>,
    pub like: Vec<String>,
    pub photo: Vec<String>,
    pub flat: bool,
    /// Changes nothing of how a matched thing looks.
    pub apart: bool,
    pub brief: Option<String>,
    pub proof: Option<String>,
    pub before: Option<String>,
    pub steps: bool,
    pub top: bool,
    pub new: bool,
    /// `--name`
    pub title: Option<String>,
    /// `--from`
    pub begin: Option<String>,
    pub why: Option<String>,
    pub command: Option<String>,
    pub here: bool,
    pub files: Vec<String>,
    /// `done --others`
    pub others: bool,
    pub group_left: Vec<(String, String)>,
    /// `tell --enough`: the user takes what is there.
    pub enough: bool,
    pub verdict: Option<String>,
    pub issues: Vec<String>,
    pub checked: Option<String>,
    pub worst: Option<String>,
    pub closer: Option<String>,
    /// `judge --left`: what is worth it and the worker did not name.
    pub more: Option<String>,
    /// `judge --fix`: what the judge corrects in an answer.
    pub fixes: Vec<String>,
    /// `told --add`: which of the finds become tasks.
    pub add: Option<String>,
    pub ended: bool,
    /// `pause --finish`
    pub finish: bool,
    /// `pause --these`
    pub these: bool,
    pub kept: bool,
    pub only: String,
    /// `after ID OTHER...`
    pub after: Vec<String>,
    pub needs: Option<String>,
    /// `own --with`: the tasks whose work in those files lands too.
    pub with: Vec<String>,
    pub key: String,
    pub reached: bool,
    pub drop: Option<i64>,
    pub whom: Option<String>,
    pub pictures: Vec<String>,
    pub shared: bool,
    pub main: Option<String>,
    /// `wrap-up`: the user's words about an origin, and their yes to a list.
    pub mine: Option<String>,
    pub theirs: Option<String>,
    pub yes: Option<String>,
    /// `wrap-up clean`: whole groups of the list, apart from single names.
    pub group: Vec<String>,
    /// `add --files`: the folders of a refactor.
    pub scope: Vec<String>,
    /// `speed --limit`
    pub limit: Option<String>,
    /// `open WORDS -- COMMAND...`
    pub run: Vec<String>,
}

impl Args {
    /// The one word of a command, or nothing.
    pub fn text(&self) -> &str {
        self.words.first().map_or("", String::as_str)
    }

    fn set(&mut self, name: &str, value: String) {
        match name {
            "id" => self.id = value,
            "ids" => self.ids.push(value),
            "words" => self.words.push(value),
            "kind" => self.kind = Some(value),
            "--as" => self.kind = Some(value),
            "--like" => self.like.push(value),
            "--photo" => self.photo.push(value),
            "--flat" => self.flat = true,
            "--apart" => self.apart = true,
            "--brief" => self.brief = Some(value),
            "--proof" => self.proof = Some(value),
            "--before" => self.before = Some(value),
            "--steps" => self.steps = true,
            "--top" => self.top = true,
            "--new" => self.new = true,
            "--name" => self.title = Some(value),
            "--from" => self.begin = Some(value),
            "--why" => self.why = Some(value),
            "command" => self.command = Some(value),
            "--here" => self.here = true,
            "files" => self.files.push(value),
            "--others" => self.others = true,
            "--enough" => self.enough = true,
            "verdict" => self.verdict = Some(value),
            "issues" => self.issues.push(value),
            "--checked" => self.checked = Some(value),
            "--worst" => self.worst = Some(value),
            "--closer" => self.closer = Some(value),
            "--left" => self.more = Some(value),
            "--fix" => self.fixes.push(value),
            "--add" => self.add = Some(value),
            "--ended" => self.ended = true,
            "--finish" => self.finish = true,
            "--these" => self.these = true,
            "--kept" => self.kept = true,
            "--only" => self.only = value,
            "others" => self.after.push(value),
            "--needs" => self.needs = Some(value),
            "--with" => self.with.push(value),
            "key" => self.key = value,
            "--reached" => self.reached = true,
            "pictures" => self.pictures.push(value),
            "--shared" => self.shared = true,
            "--main" => self.main = Some(value),
            "--mine" => self.mine = Some(value),
            "--theirs" => self.theirs = Some(value),
            "--yes" => self.yes = Some(value),
            "--group" => self.group.push(value),
            "--for" => self.whom = Some(value),
            "run" => self.run.push(value),
            "--files" => self.scope.push(value),
            "--limit" => self.limit = Some(value),
            _ => {}
        }
    }
}

type Action = fn(&Repo, &Args) -> Result<()>;

/// A word's name, followed by nothing (one), `?` (at most one), `*` (any) or `+` (at least one).
/// An option's name, followed by nothing (one value), `!` (none) or `+` (values).
struct Command(&'static str, Action, &'static [&'static str], &'static [&'static str]);

const COMMANDS: &[Command] = &[
    Command("add", add::add, &["words+"], &["--as", "--like+", "--photo+", "--flat!", "--brief", "--proof", "--before", "--steps!", "--top!", "--new!", "--name", "--apart!", "--files+"]),
    Command("as", add::choose, &["kind?", "ids*"], &["--like+", "--photo+", "--flat!", "--from", "--name", "--apart!"]),
    Command("name", add::name, &["words+"], &[]),
    Command("brief", add::deepen, &["id", "words"], &[]),
    Command("start", start::start, &["id"], &["--why", "--from"]),
    Command("proof", proof::proof, &["id", "command?"], &["--here!"]),
    Command("done", done::done, &["id", "words?", "files*"], &["--others!", "--left"]),
    Command("group", crate::group::command, &["ids+"], &["--name"]),
    Command("judge", judge::judge, &["id?", "verdict?", "issues*"], &["--checked", "--worst", "--closer", "--left", "--fix"]),
    Command("judges", unjudged::judges, &["verdict?", "words?"], &[]),
    Command("told", show::told, &["ids*"], &["--add"]),
    Command("stuck", give_back::stuck, &["id", "words"], &["--ended!"]),
    Command("ask", give_back::ask, &["id", "words"], &["--only"]),
    Command("tell", add::tell, &["id", "words"], &["--enough!"]),
    Command("after", add::after, &["id", "others*"], &["--needs"]),
    Command("own", own::own, &["id", "files"], &["--with+"]),
    Command("drop", control::drop, &["id", "words"], &["--kept!"]),
    Command("sweep", kept::sweep, &[], &[]),
    Command("open", open::open_for_user, &["words", "run*"], &[]),
    Command("pause", control::pause, &["words", "ids*"], &["--finish!", "--these!"]),
    Command("resume", control::resume, &[], &[]),
    Command("awake", screen::awake, &["key"], &[]),
    Command("reported", problems::reported, &[], &[]),
    Command("goal", wishes::goal, &["words?"], &["--reached!"]),
    Command("always", wishes::always, &["words?"], &["--drop", "--for"]),
    Command("feel", real::feel, &["pictures+"], &[]),
    Command("build", builder::build, &[], &[]),
    Command("measure", measure::measure, &[], &[]),
    Command("daily", builder::daily, &[], &[]),
    Command("wait", builder::wait, &["id?"], &[]),
    Command("show", show::show, &["id?"], &[]),
    Command("help", screen::help, &[], &[]),
    Command("init", setup::init, &[], &["--shared!", "--main"]),
    Command("speed", refactor::speed_is, &["words"], &["--limit"]),
    Command("skip", refactor::skip, &["id", "words"], &[]),
    Command("push", refactor::push, &["words?"], &[]),
    Command("wrap-up", wrap::wrapup, &["words*"], &["--from", "--mine", "--theirs", "--yes", "--group"]),
];

fn wrong(words: &[String], mut message: String) -> Error {
    if message.contains("unrecognized") {
        message.push_str(". Put all the words in one pair of quotes.");
    }
    let start = words.first().map(|name| format!("agent task {name}"));
    let lines: Vec<&str> = USAGE.lines().filter(|line| start.as_deref().is_some_and(|start| line.starts_with(start))).collect();
    Error::Stop(format!("{message}\n{}", if lines.is_empty() { USAGE.into() } else { lines.join("\n") }))
}

/// A dash and then a number, or with a space in it, is a word.
fn is_option(word: &str) -> bool {
    word.len() > 1 && word.starts_with('-') && !word.contains(' ') && word[1..].parse::<f64>().is_err()
}

fn parse(words: &[String]) -> Result<(Args, Action)> {
    let mut args = Args::default();
    let Some(name) = words.first() else { return Ok((args, screen::manage)) };
    let Some(&Command(_, action, places, options)) = COMMANDS.iter().find(|command| command.0 == name) else {
        let all: Vec<&str> = COMMANDS.iter().map(|command| command.0).collect();
        return Err(wrong(words, format!("argument name: invalid choice: '{name}' (choose from {})", all.join(", "))));
    };
    args.name = name.clone();
    let (mut given, mut unknown) = (Vec::new(), Vec::new());
    let (mut at, mut only_words) = (1, false);
    while at < words.len() {
        let word = &words[at];
        at += 1;
        if only_words || !is_option(word) {
            given.push(word.clone());
            continue;
        }
        if word == "--" {
            only_words = true;
            continue;
        }
        let (flag, mut value) = match word.split_once('=') {
            Some((flag, value)) => (flag, Some(value.to_string())),
            None => (word.as_str(), None),
        };
        // The start of an option's name is enough, when only one starts so.
        let bare = |option: &'static str| option.trim_end_matches(['!', '+']);
        let fits: Vec<&'static str> = options.iter().copied().filter(|option| flag.starts_with("--") && bare(option).starts_with(flag)).collect();
        let found = fits.iter().copied().find(|option| bare(option) == flag).or(match fits[..] {
            [one] => Some(one),
            _ => None,
        });
        let Some(option) = found else {
            unknown.push(word.clone());
            continue;
        };
        let name = bare(option);
        if option.ends_with('!') {
            if let Some(value) = value {
                return Err(wrong(words, format!("argument {name}: ignored explicit argument '{value}'")));
            }
            args.set(name, String::new());
            continue;
        }
        if args.name == "done" && name == "--left" {
            let id = value.take().or_else(|| {
                let id = words.get(at).filter(|word| !is_option(word))?.clone();
                at += 1;
                Some(id)
            });
            let why = words.get(at).filter(|word| !is_option(word));
            let (Some(id), Some(why)) = (id, why) else {
                return Err(wrong(words, "argument --left: expected ID and reason".into()));
            };
            args.group_left.push((id, why.clone()));
            at += 1;
            continue;
        }
        let many = option.ends_with('+');
        let mut values: Vec<String> = value.take().into_iter().collect();
        if values.is_empty() {
            while at < words.len() && !is_option(&words[at]) && (many || values.is_empty()) {
                values.push(words[at].clone());
                at += 1;
            }
        }
        if values.is_empty() {
            return Err(wrong(words, format!("argument {name}: expected {}", if many { "at least one argument" } else { "one argument" })));
        }
        if name == "--drop" {
            match values[0].trim().parse() {
                Ok(number) => args.drop = Some(number),
                Err(_) => return Err(wrong(words, format!("argument --drop: invalid int value: '{}'", values[0]))),
            }
            continue;
        }
        if name == "--only" && !repo::ONLY.iter().any(|(key, _)| *key == values[0]) {
            let all: Vec<&str> = repo::ONLY.iter().map(|(key, _)| *key).collect();
            return Err(wrong(words, format!("argument --only: invalid choice: '{}' (choose from {})", values[0], all.join(", "))));
        }
        if name == "--like" || name == "--photo" {
            // The last one given counts.
            if name == "--like" { args.like.clear() } else { args.photo.clear() }
        }
        for value in values {
            args.set(name, value);
        }
    }
    let needed = |place: &str| !place.ends_with(['?', '*']);
    let mut rest = given.into_iter().peekable();
    let mut missing = Vec::new();
    for (index, place) in places.iter().enumerate() {
        let name = place.trim_end_matches(['?', '*', '+']);
        let later = places[index + 1..].iter().filter(|place| needed(place)).count();
        let mut taken = 0;
        while rest.len() > 0 && (taken == 0 && needed(place) || rest.len() > later && (taken == 0 || place.ends_with(['*', '+']))) {
            args.set(name, rest.next().unwrap_or_default());
            taken += 1;
        }
        if taken == 0 && needed(place) {
            missing.push(name);
        }
    }
    if !missing.is_empty() {
        return Err(wrong(words, format!("the following arguments are required: {}", missing.join(", "))));
    }
    unknown.extend(rest);
    if !unknown.is_empty() {
        return Err(wrong(words, format!("unrecognized arguments: {}", unknown.join(" "))));
    }
    Ok((args, action))
}

/// `agent task ...` or `agent usage`, in a process that has the caller's folder, environment and files.
/// `asker` is the caller's process, which is not this one behind a daemon.
pub fn run(args: &[Vec<u8>], asker: i32) -> i32 {
    let mut caller = match Caller::own() {
        Ok(caller) => caller,
        Err(why) => {
            eprintln!("agent {}: {why}", String::from_utf8_lossy(&args[0]));
            return 1;
        }
    };
    caller.pid = asker;
    if args[0] == b"usage" {
        usage::main(&caller, &args[1..].iter().map(|word| repo::decode(word)).collect::<Vec<_>>())
    } else {
        main(&caller, &args[1..])
    }
}

/// `agent __away`, for the hook of a start: one line on what happened.
pub fn away_hook(words: &[Vec<u8>]) -> i32 {
    let Ok(caller) = Caller::own() else { return 1 };
    let words: Vec<String> = words.iter().map(|word| repo::decode(word)).collect();
    let said = Repo::open(&caller).and_then(|repo| wrap::away::hook(&repo, &words));
    caller.say(match said {
        Ok(line) => line,
        Err(Error::Stop(why)) => format!("no {}", why.lines().next().unwrap_or_default()),
        Err(_) => "no the harness could not read or write here".into(),
    });
    0
}

/// `agent task WORDS`, for this caller.
pub fn main(caller: &Caller, words: &[Vec<u8>]) -> i32 {
    let words: Vec<String> = words.iter().map(|word| repo::decode(word)).collect();
    if matches!(words.first().map(String::as_str), Some("-h" | "--help")) {
        caller.say(USAGE);
        return 0;
    }
    let command = words.first().filter(|word| !word.is_empty() && word.chars().all(char::is_alphabetic));
    problems::note_panics(caller, command.map_or_else(|| "agent task".into(), |word| format!("agent task {word}")));
    // Only in the build for tests: nothing outside can make the program crash, and what it says of one must be tried.
    #[cfg(feature = "for-tests")]
    if words.first().is_some_and(|word| word == caller.var("AGENT_TEST_CRASH")) {
        panic!("PRIVATEWORD");
    }
    // Only in the build for tests: how each kind of work was read from its file, which no command shows whole.
    #[cfg(feature = "for-tests")]
    if !caller.var("AGENT_TEST_KINDS").is_empty() {
        let read: serde_json::Map<_, _> = crate::workflows::kinds()
            .iter()
            .map(|(name, flow)| (name.clone(), serde_json::json!({"name": flow.name, "look": flow.look, "for": flow.purpose, "work": flow.work, "judge": flow.judge})))
            .collect();
        caller.say(serde_json::json!({"looks": crate::workflows::LOOKS, "kinds": read}).to_string());
        return 0;
    }
    let done = catch_signals().map_err(Error::from).and_then(|()| {
        if caller.var("AGENT_OLD_FLOW").is_empty() {
            return crate::flow::run(caller, &words);
        }
        let (args, action) = parse(&words)?;
        // The worker of another machine's task: its session may begin in the folder above the clone.
        let from = args.begin.as_ref().filter(|_| args.name == "start");
        let moved;
        let caller = match from {
            Some(_) => {
                moved = caller.in_folder(&wrap::away::clone_of(caller)?)?;
                &moved
            }
            None => caller,
        };
        // The list is all that `show` needs, so it starts no git before it.
        let mut repo = if args.name == "show" { Repo::look(caller)? } else { Repo::open(caller)? };
        // A trial in a worktree once set up the user's own checkout.
        if args.name != "show" && !repo.known.get() && repo.in_added_worktree() {
            return stop("Nothing is set up here: this project does not use agent task, and only a run in its own folder, not in a worktree, sets it up. Is it meant to? Ask the user. Report this and stop.");
        }
        // A clone without a list takes the one saved on origin.
        if let Some(branch) = from {
            wrap::away::set_up(&repo, &args.id, branch)?;
            repo = Repo::open(caller)?;
        } else if args.name != "show" && (wrap::pick_up(&repo, &args)? || refactor::restore(&repo)?) {
            repo = Repo::open(caller)?;
        }
        if repo.known.get() {
            problems::watch(caller);
            // What other machines handed back is taken in first, so that every command sees it.
            // `wait` looks itself, after it noted how things stand.
            if !matches!(args.name.as_str(), "show" | "help" | "wait") && repo.worker_slot().is_none() {
                if let Err(Error::Stop(why)) = wrap::away::take_back(&repo) {
                    caller.warn(format!("agent task: what is away was not looked at: {why}"));
                }
            }
        }
        action(&repo, &args).and_then(|()| stopped())
    });
    report(caller, done)
}
