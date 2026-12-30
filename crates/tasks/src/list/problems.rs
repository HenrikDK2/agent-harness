//! What is wrong with the harness itself, and telling the user of it: once for each problem on this computer, in a thread of its own.
//! Nothing about a project's own check or work belongs here.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::{json, Map, Value};

use super::repo::{self, now, Fields, Repo};
use super::spent::spent;
use super::{stop, usage, Args, Caller, Result};

pub const NEVER_ASKS: &str = "run Codex without such questions (T3 Code with full access, or `codex -s danger-full-access -a never`)";
const DAY: f64 = 24.0 * 3600.0;
/// Seconds that one lead has to report a problem, before another is asked to.
const HELD: f64 = 30.0 * 60.0;
/// Tokens of text on one task: room for a last line. On Anima a task had 527 (middle value of 53).
const QUIET_ENOUGH: usize = 100;
const APPS: [(&str, &str); 3] = [("Claude", "Claude Code"), ("Codex", "Codex"), ("Google", "Google's app (agy)")];

pub struct Problem {
    pub key: String,
    pub title: String,
    pub wrong: String,
    pub todo: String,
}

fn folder(caller: &Caller) -> PathBuf {
    caller.home().join(".local/state/agent-harness")
}

fn read(caller: &Caller) -> Value {
    let found = fs::read(folder(caller).join("problems.json")).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    found.filter(Value::is_object).unwrap_or_else(|| json!({}))
}

/// What all projects and leads share. One changes it at a time.
fn noted<T>(caller: &Caller, change: impl FnOnce(&mut Value) -> T) -> io::Result<T> {
    let folder = folder(caller);
    fs::create_dir_all(&folder)?;
    let lock = File::create(folder.join("problems.lock"))?;
    if !crate::sys::lock(&lock, true) {
        return Err(io::Error::last_os_error());
    }
    let mut state = read(caller);
    let before = state.to_string();
    let done = change(&mut state);
    if state.to_string() != before {
        let new = folder.join("problems.new");
        fs::write(&new, repo::list_bytes(&state).map_err(|_| io::Error::other("problems.json"))?)?;
        fs::rename(new, folder.join("problems.json"))?;
    }
    Ok(done)
}

/// A map in the notes, made when it is not there.
fn map<'a>(of: &'a mut Value, name: &str) -> &'a mut Map<String, Value> {
    if !of[name].is_object() {
        of[name] = json!({});
    }
    of[name].as_object_mut().expect("just made")
}

fn mtime_ns(file: &Path) -> Option<u128> {
    Some(fs::metadata(file).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos())
}

fn newest_code(folder: &Path, newest: &mut u128) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            newest_code(&path, newest);
        } else if path.extension() == Some(OsStr::new("py")) {
            *newest = (*newest).max(mtime_ns(&path).unwrap_or(0));
        }
    }
}

/// Changes with every update of the harness.
fn version(caller: &Caller) -> String {
    let bytes = caller.program.as_os_str().as_bytes();
    let program = Path::new(OsStr::from_bytes(bytes.strip_suffix(b" (deleted)").unwrap_or(bytes)));
    let root = program.parent().and_then(Path::parent).unwrap_or(Path::new("/"));
    let mut newest = mtime_ns(&root.join("bin/agent")).unwrap_or(0);
    newest_code(&root.join("lib"), &mut newest);
    format!("{} {newest}", root.display())
}

/// `time.strftime("%Y-%m-%d %H:%M")`
fn minute() -> String {
    #[allow(deprecated)] // Its size follows the C library that this is built with.
    let at = now() as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&at, &mut tm) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min)
}

/// An unexpected fault. Only where it happened is kept: what it says can hold the user's words or the content of a file.
pub fn crashed(caller: &Caller, run: &str, lines: &[String]) -> io::Result<()> {
    let now = version(caller);
    let key = format!("crash-{}", &repo::sha1(format!("{now}\n{}", lines.join("\n")).as_bytes())[..8]);
    noted(caller, |state| {
        let crashes = map(state, "crashes");
        let times = crashes.shift_remove(&key).map_or(0, |each| each.int("times")) + 1;
        crashes.insert(key, json!({"run": run, "lines": lines, "at": minute(), "times": times, "version": now}));
        let old: Vec<String> = crashes.keys().take(crashes.len().saturating_sub(20)).cloned().collect();
        for each in old {
            crashes.shift_remove(&each);
        }
    })
}

/// A panic is noted with its place and never its words.
pub fn note_panics(caller: &Caller, run: String) {
    let Ok(env) = caller.output.try_clone().and_then(|output| Ok((output, caller.input.try_clone()?, caller.errors.try_clone()?))) else { return };
    let (output, input, errors) = env;
    let own = Caller { folder: caller.folder.clone(), env: caller.env.clone(), pid: caller.pid, program: caller.program.clone(), input, output, errors };
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        usual(panic);
        if let Some(place) = panic.location() {
            let file = Path::new(place.file()).file_name().unwrap_or_default().to_string_lossy();
            let _ = crashed(&own, &run, &[format!("{file}:{}", place.line()), "panic".into()]);
        }
    }));
}

/// The same stop can be seen twice, so it goes by when the builder last wrote.
pub fn builder_stopped(caller: &Caller, home: &Path, log: &Path) -> io::Result<()> {
    let Some(wrote) = mtime_ns(log) else { return Ok(()) };
    noted(caller, |state| {
        let cuts = map(state, "cuts").entry(repo::text(home)).or_insert_with(|| json!({}));
        if let Some(cuts) = cuts.as_object_mut() {
            cuts.entry(wrote.to_string()).or_insert_with(|| now().into());
        }
    })
}

/// At the end of a try: what this worker wrote beside its commands. Said to it, and noted when it was more than a line.
pub fn talked(repo: &Repo, task: &Value) {
    let caller = repo.caller;
    let began = task.list("tries").last().map(|last| last.num("at"));
    // A file of another shape, or none. Nothing is guessed, and no task fails for it.
    let Some(text) = began.and_then(|began| spent(repo::notes(caller).first()?, began).ok()) else { return };
    if text <= QUIET_ENOUGH {
        return;
    }
    caller.say(format!("You wrote about {text} tokens of text beside your commands on this task. Nobody reads it: write none from here on."));
    let key = format!("{} {}.{}", repo::text(&repo.home), task.id(), task.list("tries").len());
    let _ = noted(caller, |state| {
        let talk = map(state, "talk");
        talk.insert(key, json!([now(), text]));
        let old: Vec<String> = talk.keys().take(talk.len().saturating_sub(20)).cloned().collect();
        for each in old {
            talk.shift_remove(&each);
        }
    });
}

/// What is really wrong now: a fixed key, a title, what it means for the user, and what they can do.
pub fn problems(caller: &Caller) -> Vec<Problem> {
    let state = read(caller);
    let mut found = Vec::new();
    let mut add = |key: &str, title: &str, wrong: &str, todo: String| found.push(Problem { key: key.into(), title: title.into(), wrong: wrong.into(), todo });
    for (name, app) in APPS {
        if !usage::signed_in(caller, name) {
            continue;
        }
        let why = usage::unguarded(caller, name);
        if why.is_empty() {
            continue;
        }
        if why == "asks" {
            let todo = format!("{}{}.", NEVER_ASKS[..1].to_uppercase(), &NEVER_ASKS[1..]);
            add("codex-asks", "Codex asks about commands", "Codex was started so that it asks about commands, so it can run nothing in a project that uses the harness.", todo);
            continue;
        }
        let mut todo = "Run `agent harness hooks` in a terminal, then close the app and open it again.";
        if name == "Codex" {
            let hooks = usage::codex_home(caller).join("hooks.json");
            todo = "Open Codex, type /hooks, and trust the hook that runs `agent harness guard`.";
            if !fs::read(&hooks).is_ok_and(|text| String::from_utf8_lossy(&text).contains("harness guard")) {
                todo = "Run `agent harness hooks` in a terminal. Then open Codex, type /hooks, and trust the hook.";
            }
        }
        let wrong = format!("{app} does not run the harness's safety check, so its agents are not guarded and get no work from the harness.");
        add(&format!("hook-{}", name.to_lowercase()), &format!("{app} is not guarded"), &wrong, todo.into());
    }
    // Inside a room they are there, and no second one can be tried.
    if caller.var_os("AGENT_ROOM").is_none() && !crate::room::walls() {
        add("walls", "No walls around agents", "This computer cannot wall agents off, so their commands can reach your screen and the main copy of your projects.",
            "Nothing to do but pass this on to whoever looks after the harness.".into());
    }
    let often = |cuts: &Value| cuts.as_object().is_some_and(|cuts| cuts.values().filter(|at| now() - at.as_f64().unwrap_or(0.0) < DAY).count() > 1);
    if state["cuts"].as_object().is_some_and(|homes| homes.values().any(often)) {
        add("builder", "Finished work gets stuck", "The part that checks and saves finished work stopped in the middle twice within a day. It starts again by itself, but work arrives late.",
            "Nothing to do but pass this on to whoever looks after the harness.".into());
    }
    let talk: Vec<i64> = state["talk"]
        .as_object()
        .into_iter()
        .flat_map(|talk| talk.values())
        .filter(|each| now() - each[0].as_f64().unwrap_or(0.0) < DAY)
        .map(|each| each[1].as_i64().unwrap_or(0))
        .collect();
    if talk.len() > 2 {
        let wrong = format!("In {} tasks within a day, workers wrote about {} tokens of text beside their commands. Nobody reads it, and it uses up your limits.", talk.len(), talk.iter().sum::<i64>());
        add("talk", "Agents write text nobody reads", &wrong, "Nothing to do but pass this on to whoever looks after the harness. Workers are told to write only commands, and each is told when it did not. No app can forbid it.".into());
    }
    if let Some(crashes) = state["crashes"].as_object().filter(|crashes| !crashes.is_empty()) {
        let now = version(caller);
        for (key, each) in crashes.iter().filter(|(_, each)| each.str("version") == now) {
            let todo = format!("Nothing to do but pass this on to whoever looks after the harness: `{}`, {} times, last {}: {}", each.str("run"), each.int("times"), each.str("at"), each.strs("lines").join(" | "));
            add(key, "The harness crashed", "The harness itself crashed, so a step of the work may not have happened.", todo);
        }
    }
    found
}

/// Walls can be there in one sandbox and not in another, so only the one that missed them can say that they are back.
fn place(key: &str) -> String {
    if key == "walls" { repo::text(&crate::room::walls_file()) } else { String::new() }
}

/// For what only the one who saw it end can say: an hour without a refusal does not mean that Codex stopped asking.
pub fn forget(caller: &Caller, key: &str) -> io::Result<()> {
    if read(caller)["told"].get(key).is_some() {
        noted(caller, |state| {
            map(state, "told").shift_remove(key);
        })?;
    }
    Ok(())
}

/// The lead's step for one problem that nobody has reported, or nothing.
pub fn step(repo: &Repo, who: &str) -> io::Result<Option<String>> {
    let caller = repo.caller;
    let found = problems(caller);
    if found.is_empty() && !folder(caller).join("problems.json").exists() {
        return Ok(None);
    }
    let who = format!("{} {who}", repo::text(&repo.home));
    noted(caller, |state| {
        map(state, "told");
        map(state, "claims");
        let keys: Vec<String> = [&state["told"], &state["claims"]].iter().filter_map(|each| each.as_object()).flat_map(|each| each.keys().cloned()).collect();
        for key in keys {
            let gone = !found.iter().any(|each| each.key == key) && !key.starts_with("crash-");
            let said = state["told"].get(&key).map_or(String::new(), |said| said.as_str().unwrap_or("?").to_string());
            // It went away, so next time it is news.
            if gone && (said.is_empty() || said == place(&key)) {
                map(state, "claims").shift_remove(&key);
                // Talk is told once: a quiet day does not cure it.
                if key != "codex-asks" && key != "talk" {
                    map(state, "told").shift_remove(&key);
                }
            }
        }
        for Problem { key, title, wrong, todo } in &found {
            let claim = &state["claims"][key.as_str()];
            let other = claim[0].as_str().is_some_and(|holder| holder != who) && now() - claim[1].as_f64().unwrap_or(0.0) < HELD;
            if state["told"].get(key).is_some() || other {
                continue;
            }
            map(state, "claims").insert(key.clone(), json!([who, now()]));
            return Some(format!(
                "Something is wrong with the harness itself, and the user must hear of it. Open ONE new top-level thread with your app's tool for that \
                 (in T3 Code `t3_thread_launch`), on the cheapest model, with `title` \"Harness: {title}\" and as `message`, word for word:\n\
                 \x20    The agent harness found a problem with itself. Tell me about it in plain words, as I do not program, and answer my questions. \
                 Change nothing by yourself, and do not run `agent task`.\n\
                 \x20    What is wrong: {wrong}\n     What to do: {todo}\n\
                 \x20  No such tool here? Put what is wrong and what to do on its own line at the top of your next reply.\n\
                 \x20  Only after one of the two: agent task reported {key}\n   Do not wait for that thread. Go on with the work."
            ));
        }
        None
    })
}

/// `agent task reported KEY`
pub fn reported(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    if repo.worker_slot().is_some() || !caller.var("AGENT_ID").is_empty() {
        return stop("Only the lead reports problems of the harness.");
    }
    let said = place(&args.key);
    noted(caller, |state| {
        map(state, "told").insert(args.key.clone(), said.into());
        map(state, "claims").shift_remove(&args.key);
    })?;
    caller.say("Noted. Now run: agent task");
    Ok(())
}
