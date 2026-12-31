//! What is wrong with the harness itself, a lead that is stuck included, and telling the user of it: all of it on this
//! computer in one thread. Nothing about a project's own check or work belongs here.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::{json, Map, Value};

use super::repo::{self, now, Fields, Repo};
use super::spent::spent;
use super::titles;
use super::{stop, usage, Args, Caller, Result, STOPPED};

pub const NEVER_ASKS: &str = "run Codex without such questions (T3 Code with full access, or `codex -s danger-full-access -a never`)";
const DAY: f64 = 24.0 * 3600.0;
/// Seconds that one lead has to report a problem, before another is asked to.
const HELD: f64 = 30.0 * 60.0;
/// Tokens of text on one task: room for a last line. On Anima a task had 527 (middle value of 53).
const QUIET_ENOUGH: usize = 100;
/// Only this much is worth the user's time, and only when three tasks in a day have it.
const MUCH: usize = 500;
const APPS: [(&str, &str); 3] = [("Claude", "Claude Code"), ("Codex", "Codex"), ("Google", "Google's app (agy)")];

/// The apps whose input the guard may no longer read: the note's name, what to call it, and in a title.
const BLIND: [(&str, &str, &str); 4] = [("claude", "Claude Code", "Claude"), ("codex", "Codex", "Codex"), ("agy", "Google's app (agy)", "Google"), ("app", "one of your apps", "")];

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

/// Changes with every update of the harness.
fn version(caller: &Caller) -> String {
    let bytes = caller.program.as_os_str().as_bytes();
    let program = Path::new(OsStr::from_bytes(bytes.strip_suffix(b" (deleted)").unwrap_or(bytes)));
    let root = program.parent().and_then(Path::parent).unwrap_or(Path::new("/"));
    let newest = mtime_ns(&root.join("bin/agent")).unwrap_or(0);
    format!("{} {newest}", root.display())
}

/// `time.strftime("%Y-%m-%d %H:%M")`
pub(crate) fn minute(at: f64) -> String {
    #[allow(deprecated)] // Its size follows the C library that this is built with.
    let at = at as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&at, &mut tm) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min)
}

/// An unexpected fault. Only where it happened is kept: what it says can hold the user's words or the content of a file.
pub fn crashed(caller: &Caller, run: &str, lines: &[String]) -> io::Result<()> {
    let this = version(caller);
    let key = format!("crash-{}", &repo::sha1(format!("{this}\n{}", lines.join("\n")).as_bytes())[..8]);
    noted(caller, |state| {
        let crashes = map(state, "crashes");
        let times = crashes.shift_remove(&key).map_or(0, |each| each.int("times")) + 1;
        crashes.insert(key, json!({"run": run, "lines": lines, "at": minute(now()), "times": times, "version": this}));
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

/// When the user's systemd began, as a file's time in nanoseconds. A logout, a reboot and a soft-reboot each start it anew.
fn session_began() -> Option<u128> {
    let uid = crate::sys::uid();
    let processes = fs::read_to_string(format!("/sys/fs/cgroup/user.slice/user-{uid}.slice/user@{uid}.service/init.scope/cgroup.procs")).ok()?;
    let oldest = processes.lines().filter_map(|pid| repo::began(pid.parse().ok()?)).min()?;
    Some(oldest as u128 * 1_000_000_000)
}

/// Only a builder that died by itself counts. A stop from outside is no fault: it heard a signal and said so, or the
/// user's session has ended since it wrote. The same death can be seen twice, so it goes by when the builder last wrote.
pub fn builder_stopped(caller: &Caller, home: &Path, log: &Path) -> io::Result<()> {
    let Some(wrote) = mtime_ns(log) else { return Ok(()) };
    let heard = fs::read(log).is_ok_and(|said| String::from_utf8_lossy(&said).contains(STOPPED));
    if heard || session_began().is_some_and(|began| began > wrote) {
        return Ok(());
    }
    noted(caller, |state| {
        let died = map(state, "died").entry(repo::text(home)).or_insert_with(|| json!({}));
        if let Some(died) = died.as_object_mut() {
            died.entry(wrote.to_string()).or_insert_with(|| now().into());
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
    caller.say(format!("You wrote about {text} tokens of text beside your commands on this task. Nobody reads it: write none from here on. If you must say something, only `Working.`"));
    if text <= MUCH {
        return;
    }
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

fn cache(caller: &Caller) -> PathBuf {
    let caches = caller.var_os("XDG_CACHE_HOME").filter(|folder| !folder.is_empty()).map_or_else(|| caller.home().join(".cache"), |folder| caller.folder.join(folder));
    caches.join("agent-harness")
}

/// An agent's command that went through the guard runs in a room, and `agent task` in it reaches out through the door.
/// Neither that, nor did the guard ever see a command of this session: the app does not call it, whatever its settings
/// say. Said the second time only, as a false alarm is worse than a late one.
pub fn watch(caller: &Caller) {
    if caller.var_os("AGENT_ROOM").is_some() || caller.var_os("AGENT_DOOR").is_some() {
        return;
    }
    let sessions: Vec<(&str, &str)> = [("claude", "CLAUDE_CODE_SESSION_ID"), ("codex", "CODEX_THREAD_ID")]
        .into_iter()
        .map(|(app, variable)| (app, caller.var(variable)))
        .filter(|(_, key)| key.chars().count() >= 8 && key.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-'))
        .collect();
    // One app's agent inside another's: nobody knows whose command this is.
    let [(app, session)] = sessions[..] else { return };
    let cache = cache(caller);
    if cache.join(format!("seen-{session}")).exists() || fs::create_dir_all(&cache).is_err() {
        return;
    }
    let missed = cache.join(format!("missed-{session}"));
    let note = if missed.exists() { cache.join(format!("unseen-{app}")) } else { missed };
    let _ = File::create(note);
}

/// What is really wrong now: a fixed key, a title, what it means for the user, and what they can do.
pub fn problems(caller: &Caller) -> Vec<Problem> {
    let state = read(caller);
    let mut found = Vec::new();
    let mut add = |key: &str, title: &str, wrong: &str, todo: String| found.push(Problem { key: key.into(), title: title.into(), wrong: wrong.into(), todo });
    for (key, each) in state["stuck"].as_object().into_iter().flatten() {
        add(key, &format!("The lead of {} is stuck", name(key, true)), each.str("wrong"), each.str("todo").into());
    }
    for (name, app) in APPS {
        if !usage::signed_in(caller, name) {
            continue;
        }
        let mut why = usage::unguarded(caller, name);
        if why.is_empty() && cache(caller).join(format!("unseen-{}", name.to_lowercase())).exists() {
            why = "hook";
        }
        if why.is_empty() {
            continue;
        }
        if why == "asks" && fs::read(cache(caller).join("codex-asks")).is_ok_and(|said| said == b"unread") {
            add("codex-unread", "The harness cannot read how Codex was started", "Codex keeps its own notes in a new form, so the harness cannot tell whether it may ask you, and runs none of its commands in a project.",
                "Nothing to do but pass this on to whoever looks after the harness.".into());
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
    for (who, app, _) in BLIND {
        // One that still cannot be read notes it again.
        let lately = fs::metadata(cache(caller).join(format!("blind-{who}"))).and_then(|found| found.modified()).is_ok_and(|at| at.elapsed().map_or(true, |age| age.as_secs_f64() < DAY));
        if lately {
            let wrong = format!("What {app} hands the harness's safety check has changed, so commands of its agents can run unguarded.");
            add(&format!("blind-{who}"), &format!("The safety check cannot read {app}"), &wrong, "Nothing to do but pass this on to whoever looks after the harness.".into());
        }
    }
    let known: Value = fs::read(folder(caller).join("usage.json")).ok().and_then(|said| serde_json::from_slice(&said).ok()).unwrap_or_default();
    for (name, each) in known.as_object().into_iter().flatten() {
        let failing = each.get("failing").and_then(Value::as_f64).is_some_and(|since| now() - since > DAY);
        if let Some((_, app)) = APPS.iter().find(|(each, _)| each == name).filter(|_| failing && !each.is("off") && each.get("at").is_some() && usage::signed_in(caller, name)) {
            let wrong = format!("For a day the harness has not been able to read how much of your {name} limit is left, so it may send work to the wrong one.");
            add(&format!("usage-{}", name.to_lowercase()), &format!("What is left of {app} cannot be read"), &wrong, format!("If you are signed in to {app}, pass this on to whoever looks after the harness."));
        }
    }
    let refusing = titles::refused(caller);
    if !refusing.is_empty() {
        let wrong = format!("T3 Code {refusing} answers the harness otherwise than expected, so it no longer names the threads of its workers or clears them away. No work is harmed.");
        add("t3", "Threads are not named or cleared away", &wrong, "Nothing to do but pass this on to whoever looks after the harness. It tries again by itself once a day.".into());
    }
    // Inside a room they are there, and no second one can be tried.
    if caller.var_os("AGENT_ROOM").is_none() && crate::room::walls_missed() {
        add("walls", "No walls around agents", "This computer cannot wall agents off, so their commands can reach your screen and the main copy of your projects.",
            "Nothing to do but pass this on to whoever looks after the harness.".into());
    }
    let often = |died: &Value| died.as_object().is_some_and(|died| died.values().filter(|at| now() - at.as_f64().unwrap_or(0.0) < DAY).count() > 1);
    if state["died"].as_object().is_some_and(|homes| homes.values().any(often)) {
        add("builder", "Finished work gets stuck", "The part that checks and saves finished work stopped in the middle twice within a day. It starts again by itself, but work arrives late.",
            "Nothing to do but pass this on to whoever looks after the harness.".into());
    }
    let talk: Vec<i64> = state["talk"]
        .as_object()
        .into_iter()
        .flat_map(|talk| talk.values())
        .filter(|each| now() - each[0].as_f64().unwrap_or(0.0) < DAY)
        .map(|each| each[1].as_i64().unwrap_or(0))
        .filter(|&text| text > MUCH as i64)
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

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// A problem in the few words of the thread's title. One that stands alone says more.
fn name(key: &str, alone: bool) -> String {
    let pick = |one: &str, more: &str| if alone { one.to_string() } else { more.to_string() };
    // `stuck-HASH-PROJECT`
    if let Some(project) = key.strip_prefix("stuck-").and_then(|rest| rest.split_once('-')) {
        return project.1.to_string();
    }
    if let Some(who) = key.strip_prefix("blind-") {
        let short = BLIND.iter().find(|(each, _, _)| *each == who).map_or("", |(_, _, short)| short);
        return if short.is_empty() { pick("guard blind", "guard") } else { pick(&format!("{short} not guarded"), short) };
    }
    if let Some(who) = key.strip_prefix("hook-") {
        let short = capital(who);
        return pick(&format!("{short} not guarded"), &short);
    }
    if let Some(who) = key.strip_prefix("usage-") {
        let who = capital(who);
        return pick(&format!("{who} usage unknown"), &format!("{who} usage"));
    }
    match key {
        "t3" => pick("T3 answers wrong", "T3"),
        "codex-unread" => pick("Codex blocked", "Codex"),
        "codex-asks" => pick("Codex asks", "Codex"),
        "walls" => pick("no walls", "walls"),
        "builder" => pick("work stuck", "stuck work"),
        "talk" => "agents talk".into(),
        _ => "crash".into(),
    }
}

/// The title of the one thread. It is read in a narrow list, so the worst comes first and it stays short.
fn title(keys: Vec<String>) -> String {
    let (stuck, mut keys): (Vec<String>, Vec<String>) = keys.into_iter().partition(|key| key.starts_with("stuck-"));
    let rank = |key: &str| {
        let ranks: [&[&str]; 8] = [&["hook-", "blind-"], &["codex-"], &["t3"], &["walls"], &["builder"], &["usage-"], &["crash-"], &["talk"]];
        ranks.iter().position(|starts| starts.iter().any(|start| key.starts_with(start))).unwrap_or(9)
    };
    keys.sort_by(|one, other| rank(one).cmp(&rank(other)).then_with(|| one.cmp(other)));
    keys.dedup();
    let mut names: Vec<String> = Vec::new();
    for key in &keys {
        let name = name(key, keys.len() == 1);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let count = if names.len() > 1 { format!(" ({})", names.len()) } else { String::new() };
    let mut parts = Vec::new();
    // A lead that does nothing stops all the work of its project, so it comes first.
    if !stuck.is_empty() {
        parts.push(format!("LEAD STUCK: {}", stuck.iter().map(|key| name(key, true)).collect::<Vec<_>>().join(", ")));
    }
    if !names.is_empty() {
        parts.push(format!("HARNESS BROKEN{count}: {}", names.join(", ")));
    }
    if parts.is_empty() {
        return String::new(); // Nothing is wrong, so there is no thread to see.
    }
    let text = format!("\u{26a0}\u{fe0f} {}", parts.join("; "));
    if text.chars().count() <= 60 {
        text
    } else {
        text.chars().take(59).chain(['\u{2026}']).collect()
    }
}

/// What to say now: the keys that are news, and the title of all that is wrong.
fn untold(state: &mut Value, found: &[Problem], thread: bool) -> (Vec<String>, String) {
    map(state, "told");
    if let Some(state) = state.as_object_mut() {
        // Of the time when the leads opened the thread, or each problem had one: not opened by the harness.
        state.shift_remove("thread");
        state.shift_remove("claims");
    }
    let present = |key: &str| found.iter().any(|each| each.key == key);
    let keys: Vec<String> = map(state, "told").keys().cloned().collect();
    for key in keys {
        let said = state["told"].get(&key).map_or(String::new(), |said| said.as_str().unwrap_or("?").to_string());
        // It went away, so next time it is news. See `forget` for Codex, and talk is told once: a quiet day does not cure it.
        if !present(&key) && !key.starts_with("crash-") && (said.is_empty() || said == place(&key)) && key != "codex-asks" && key != "talk" {
            map(state, "told").shift_remove(&key);
        }
    }
    let mut news: Vec<String> = found.iter().filter(|each| state["told"].get(&each.key).is_none()).map(|each| each.key.clone()).collect();
    let kept = map(state, "told").keys().filter(|key| !key.starts_with("crash-") && *key != "talk").cloned();
    let title = title(found.iter().map(|each| each.key.clone()).chain(kept).collect());
    // A crash that keeps coming back in new forms sends one message a day. All else is told at once, as is what brings a thread back.
    if thread && !state.str("title").is_empty() && now() - state.num("sent") < DAY {
        news.retain(|key| !key.starts_with("crash-"));
    }
    (news, title)
}

fn listed(found: &[Problem], keys: &[String], indent: &str) -> String {
    let those = found.iter().filter(|each| keys.contains(&each.key));
    those.enumerate().map(|(number, each)| format!("{indent}{}. {}. {}\n{indent}   What to do: {}\n", number + 1, each.title, each.wrong, each.todo)).collect()
}

/// A lead that is stuck, or with `None` one that is well again.
pub(crate) fn stuck(caller: &Caller, project: &Path, is: Option<(&str, &str)>) -> io::Result<()> {
    let name = project.file_name().unwrap_or_default().to_string_lossy();
    let key = format!("stuck-{}-{name}", &repo::sha1(project.as_os_str().as_bytes())[..8]);
    noted(caller, |state| match is {
        Some((wrong, todo)) => {
            map(state, "stuck").insert(key, json!({"wrong": wrong, "todo": todo}));
        }
        None => {
            map(state, "stuck").shift_remove(&key);
        }
    })
}

/// In an app with threads the harness tells the user itself: it opens its one warning thread, writes in it, names it
/// and settles it, and touches no other. `lead` is a thread in whose project and with whose model a new one is made.
pub(crate) fn warn(server: &mut titles::Server, lead: &str) -> std::result::Result<(), titles::Fail> {
    let caller = server.caller;
    let at = folder(caller);
    fs::create_dir_all(&at)?;
    let lock = File::create(at.join("warning.lock"))?;
    if !crate::sys::lock(&lock, true) {
        return Ok(());
    }
    let found = problems(caller);
    let (mut news, title, mut key) = noted(caller, |state| {
        let opened = state.str("opened").to_string();
        let (news, title) = untold(state, &found, !opened.is_empty());
        (news, title, opened)
    })?;
    let busy = |thread: &Value| matches!(thread.str("status"), "running" | "preparing" | "waiting");
    let mut thread = None;
    if !key.is_empty() {
        match server.thread(&key) {
            Ok(it) if it["archived"] != true => thread = Some(it),
            // Gone or put into the archive: it is left alone from here on.
            Ok(_) | Err(titles::Fail::Refused) => key.clear(),
            Err(why) => return Err(why),
        }
    }
    if title.is_empty() {
        match &thread {
            Some(thread) if busy(thread) => return Ok(()), // The user talks with it: the next time.
            Some(thread) if thread["settled"] != true => {
                server.command(&["thread", "settle", &key])?;
            }
            _ => {}
        }
        noted(caller, |state| state["title"] = "".into())?;
        return Ok(());
    }
    let new = thread.is_none();
    if new {
        if news.is_empty() {
            // It was told in a thread that is no more. A new one is opened when there is something new.
            return Ok(());
        }
        news = found.iter().map(|each| each.key.clone()).collect();
        let lead = server.thread(lead)?;
        key = titles::new_id()?;
        server.dispatch(json!({"type": "thread.create", "threadId": key, "projectId": lead["projectId"], "title": title,
            "modelSelection": {"instanceId": lead["providerInstanceId"], "model": lead["model"]}, "runtimeMode": "approval-required",
            "interactionMode": "default", "branch": null, "worktreePath": null, "createdBy": "agent", "creationSource": "mcp"}))?;
        noted(caller, |state| state["opened"] = key.clone().into())?;
    }
    if !news.is_empty() && !thread.as_ref().is_some_and(busy) {
        if thread.as_ref().is_some_and(|thread| thread["settled"] == true) {
            server.command(&["thread", "unsettle", &key])?;
        }
        let message = format!(
            "The agent harness has this to tell you:\n\n{}\nWrite here if you want it explained. (For the agent that answers: plain words for someone who does not program, change nothing by yourself, and do not run `agent task`.)",
            listed(&found, &news, "")
        );
        // A message whose start is held back, and then let go of: the user reads it, and no model is asked.
        server.dispatch(json!({"type": "message.dispatch", "threadId": key, "messageId": titles::new_id()?, "text": message, "attachments": [],
            "dispatchMode": {"type": "defer_start"}, "createdBy": "agent", "creationSource": "mcp"}))?;
        let held = server.thread(&key)?;
        server.dispatch(json!({"type": "run.interrupt", "threadId": key, "runId": held["activeRunId"]}))?;
        noted(caller, |state| {
            for each in &news {
                let said = place(each);
                map(state, "told").insert(each.clone(), said.into());
            }
            state["sent"] = now().into();
        })?;
    }
    if thread.is_some_and(|thread| thread.str("title") != title) {
        server.rename(&key, &title)?;
    }
    noted(caller, |state| state["title"] = title.clone().into())?;
    Ok(())
}

/// The lead's step about the harness's own problems, where the app has no threads for the harness to tell them in.
pub fn step(repo: &Repo, who: &str) -> io::Result<Option<String>> {
    let caller = repo.caller;
    let found = problems(caller);
    if found.is_empty() && !folder(caller).join("problems.json").exists() {
        return Ok(None);
    }
    if titles::threads(caller) {
        let due = noted(caller, |state| {
            let thread = !state.str("opened").is_empty();
            let (news, title) = untold(state, &found, thread);
            !news.is_empty() || thread && state.str("title") != title
        })?;
        if due {
            titles::apart(vec!["warn".into(), caller.var("T3CODE_THREAD_ID").into()]);
        }
        return Ok(None);
    }
    let session = if who.is_empty() { [caller.var("CLAUDE_CODE_SESSION_ID"), caller.var("CODEX_THREAD_ID")].concat() } else { who.to_string() };
    let who = format!("{} {session}", repo::text(&repo.home));
    let news = noted(caller, |state| {
        let (news, _) = untold(state, &found, false);
        let claim = &state["claim"];
        let other = claim[0].as_str().is_some_and(|holder| holder != who) && now() - claim[1].as_f64().unwrap_or(0.0) < HELD;
        if news.is_empty() || other {
            return None;
        }
        state["claim"] = json!([who, now(), news]);
        Some(news)
    })?;
    Ok(news.map(|news| {
        format!(
            "Something is wrong with the harness itself, and the user must hear of it. Put all of it, what is wrong and what to do, in plain words at the top of your next reply. Change nothing by yourself:\n{}\x20  Only after that: agent task reported",
            listed(&found, &news, "     ")
        )
    }))
}

/// `agent task reported`
pub fn reported(repo: &Repo, _args: &Args) -> Result<()> {
    let caller = repo.caller;
    if repo.worker_slot().is_some() || !caller.var("AGENT_ID").is_empty() {
        return stop("Only the lead reports problems of the harness.");
    }
    noted(caller, |state| {
        let claim = state.as_object_mut().and_then(|state| state.shift_remove("claim")).unwrap_or_default();
        let keys: Vec<String> = claim[2].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
        for key in &keys {
            let said = place(key);
            map(state, "told").insert(key.clone(), said.into());
        }
        if !keys.is_empty() {
            state["sent"] = now().into();
        }
    })?;
    caller.say("Noted. Now run: agent task");
    Ok(())
}
