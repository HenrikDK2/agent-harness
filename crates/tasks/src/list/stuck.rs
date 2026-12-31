//! A lead that does nothing. At each `agent task` the lead notes itself: its thread in an app that lists them, and the
//! file in which its app keeps what it does. The daemon looks at those alone, once a minute. Stuck is (a) an open turn
//! with nothing running in it, or (b) an ended one that left what only the lead can do. In T3 Code it is started again,
//! once. Else, or when that does not help, the user is told.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{json, Value};

use super::repo::{self, now, Fields, Repo};
use agent_base::provider::Provider;
use super::{problems, titles, Caller};

/// Healthy leads were silent for up to 12 minutes in an open turn with nothing running: one quiet for longer hangs.
const HANGS: f64 = 15.0 * 60.0;
/// One and a half of the lead's wake-ups.
const GONE: f64 = 30.0 * 60.0;
/// Seconds after a start again in which no second one is made.
const AGAIN: f64 = 3600.0;
/// Of a session file only the end says how its turn stands.
const END: u64 = 4 << 20;

pub fn folder(home: &Path) -> PathBuf {
    home.join(".local/state/agent-harness/leads")
}

/// Whether there is a lead to look at, in this process's home.
pub fn any() -> bool {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let found = fs::read_dir(folder(&home)).into_iter().flatten().flatten();
    found.into_iter().any(|entry| entry.path().extension().is_some_and(|end| end == "json"))
}

/// Between two looks. A lead counts as stuck after minutes, so once a minute is enough.
pub fn every() -> Duration {
    // Only the build that the tests run has this.
    #[cfg(feature = "for-tests")]
    if let Some(short) = std::env::var("AGENT_TEST_EVERY").ok().and_then(|said| said.parse().ok()) {
        return Duration::from_secs(short);
    }
    Duration::from_secs(60)
}

fn note_file(repo: &Path) -> String {
    format!("{}.json", &repo::sha1(repo.to_string_lossy().as_bytes())[..12])
}

fn read(file: &Path) -> Value {
    let found = fs::read(file).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    found.filter(Value::is_object).unwrap_or_else(|| json!({}))
}

fn lock(caller: &Caller, name: &str, wait: bool) -> Option<File> {
    let folder = folder(&caller.home());
    fs::create_dir_all(&folder).ok()?;
    let file = File::create(folder.join(name)).ok()?;
    crate::sys::lock(&file, wait).then_some(file)
}

/// The note of one lead. One changes it at a time.
fn noted<T>(caller: &Caller, file: &Path, change: impl FnOnce(&mut Value) -> T) -> io::Result<T> {
    let _lock = lock(caller, "notes.lock", true).ok_or_else(|| io::Error::other("leads"))?;
    let mut note = read(file);
    let done = change(&mut note);
    let new = file.with_extension("new");
    fs::write(&new, note.to_string())?;
    fs::rename(new, file)?;
    Ok(done)
}

fn parent(pid: i32) -> Option<i32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(')')?.1.split_ascii_whitespace().nth(1)?.parse().ok()
}

/// The app that runs the lead's commands: the first above this command that is no shell.
fn app(pid: i32) -> Option<(i32, i64)> {
    let mut at = parent(pid)?;
    while at > 1 {
        let name = fs::read_to_string(format!("/proc/{at}/comm")).ok()?;
        if !matches!(name.trim_end(), "sh" | "bash" | "zsh" | "fish" | "dash" | "agent") {
            return Some((at, repo::began(at)?));
        }
        at = parent(at)?;
    }
    None
}

/// At each `agent task` of the lead. It is alive, so it is not stuck.
pub(crate) fn note(repo: &Repo) {
    let caller = repo.caller;
    let sessions = repo::sessions(caller);
    // One app's agent inside another's: nobody knows whose file says what the lead does.
    let (kind, session) = match sessions[..] {
        [(app, key)] => {
            // Google's app names the folder after the session, the others the file.
            let own = |file: &Path| match app {
                Provider::Claude | Provider::Codex => file.file_name().is_some_and(|name| name.to_string_lossy().ends_with(&format!("{key}.jsonl"))),
                Provider::Google => file.components().any(|part| part.as_os_str() == key),
            };
            let file = repo::notes(caller).into_iter().find(|file| own(file));
            (app.app(), file.map_or_else(String::new, |file| repo::text(&file)))
        }
        _ => ("", String::new()),
    };
    let thread = caller.var("T3CODE_THREAD_ID");
    let folder = folder(&caller.home());
    let project = repo.checkout().unwrap_or_else(|| repo.here.clone());
    let file = folder.join(note_file(&project));
    if thread.is_empty() && session.is_empty() {
        return; // Nobody knows who this is: the user in a terminal, or an app that names no session.
    }
    let (pid, began) = app(caller.pid).unwrap_or_default();
    let was = noted(caller, &file, |note| {
        let was = note.clone();
        *note = json!({"repo": repo::text(&project), "thread": thread, "kind": kind, "file": session, "pid": pid, "began": began, "at": now()});
        if was["restart"].is_object() {
            note["restart"] = was["restart"].clone();
        }
        was
    });
    if was.is_ok_and(|was| was.is("told")) {
        let _ = problems::stuck(caller, &project, None);
    }
    agent_client::client::through_daemon(&[b"__leads".to_vec()]);
}

/// What is printed on top of the list's screen where no thread can tell the user.
pub(crate) fn said(repo: &Repo) -> Option<String> {
    let caller = repo.caller;
    let project = repo.checkout().unwrap_or_else(|| repo.here.clone());
    let note = read(&folder(&caller.home()).join(note_file(&project)));
    let unheard = !note.is("told") || !note.str("thread").is_empty() && titles::refused(caller).is_empty();
    (!unheard).then(|| format!("Tell the user this first, in your reply:\n{}\n", note.str("say")))
}

/// How the lead's turn stands, from the end of its file.
#[derive(Default)]
struct Turn {
    seen: bool,
    open: bool,
    /// The user stopped it.
    stopped: bool,
    calls: Vec<String>,
    /// What runs beside the turn.
    beside: Vec<String>,
}

fn tail(file: &Path) -> Option<String> {
    let mut file = File::open(file).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(END))).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn claude(turn: &mut Turn, line: &str, said: &Value) {
    turn.beside.retain(|key| !line.contains(&format!("<tool-use-id>{key}</tool-use-id>")));
    if said["isSidechain"] == true {
        return;
    }
    let content = &said["message"]["content"];
    let parts = content.as_array().map_or(&[][..], Vec::as_slice);
    match said.str("type") {
        "user" => {
            let results: Vec<&str> = parts.iter().filter(|part| part.str("type") == "tool_result").map(|part| part.str("tool_use_id")).collect();
            if !results.is_empty() {
                turn.calls.retain(|key| !results.contains(&key.as_str()));
                let kept = &said["toolUseResult"];
                if kept.is("backgroundTaskId") || kept["isAsync"] == true {
                    turn.beside.extend(results.iter().map(|key| key.to_string()));
                }
            } else if said["isMeta"] == true {
                return;
            } else {
                let text = content.as_str().unwrap_or_else(|| parts.first().map_or("", |part| part.str("text")));
                turn.stopped = text.starts_with("[Request interrupted by user");
                turn.open = !turn.stopped;
                turn.calls.clear();
                turn.seen = true;
                return;
            }
            turn.open = true;
        }
        "assistant" => {
            turn.calls.extend(parts.iter().filter(|part| part.str("type") == "tool_use").map(|part| part.str("id").to_string()));
            turn.open = said["isApiErrorMessage"] != true && !matches!(said["message"].str("stop_reason"), "end_turn" | "stop_sequence");
            turn.stopped = false;
            if !turn.open {
                turn.calls.clear();
            }
        }
        "system" if matches!(said.str("subtype"), "turn_duration" | "stop_hook_summary") => turn.open = false,
        _ => return,
    }
    turn.seen = true;
}

/// Codex gives a long command back while it runs on, and says so.
const RUNNING: &str = "Process running with session ID ";

fn codex(turn: &mut Turn, polls: &mut Vec<(String, String)>, said: &Value) {
    let payload = &said["payload"];
    let kind = payload.str("type");
    match said.str("type") {
        "event_msg" if matches!(kind, "task_started" | "task_complete" | "turn_aborted") => {
            turn.open = kind == "task_started";
            turn.stopped = kind == "turn_aborted";
            turn.calls.clear();
        }
        "response_item" if kind.ends_with("_call") && payload.is("call_id") => {
            turn.calls.push(payload.str("call_id").into());
            if payload.str("name") == "write_stdin" {
                let given: Value = serde_json::from_str(payload.str("arguments")).unwrap_or_default();
                polls.push((payload.str("call_id").into(), given["session_id"].to_string()));
            }
        }
        "response_item" if kind.ends_with("_call_output") => {
            turn.calls.retain(|key| key != payload.str("call_id"));
            let output = payload["output"].to_string();
            match output.split_once(RUNNING) {
                Some((_, rest)) => turn.beside.push(rest.chars().take_while(char::is_ascii_digit).collect()),
                None => {
                    if let Some((_, session)) = polls.iter().find(|(key, _)| key == payload.str("call_id")) {
                        turn.beside.retain(|each| each != session);
                    }
                }
            }
        }
        _ => return,
    }
    turn.seen = true;
}

/// Google's app writes one step a line: what the user said, what the model answered with the tools it calls, and the rest.
fn google(turn: &mut Turn, said: &Value) {
    match said.str("type") {
        "USER_INPUT" => {
            turn.open = true;
            turn.stopped = false;
            turn.calls.clear();
        }
        "PLANNER_RESPONSE" => {
            turn.open = said["tool_calls"].as_array().is_some_and(|calls| !calls.is_empty());
            turn.calls = if turn.open { vec![String::new()] } else { Vec::new() };
        }
        // What a tool or the app says ends the wait for the calls.
        "GENERIC" | "SYSTEM_MESSAGE" | "ERROR_MESSAGE" => turn.calls.clear(),
        _ => return,
    }
    turn.seen = true;
}

fn turn(kind: &str, file: &Path) -> Turn {
    let mut turn = Turn::default();
    let mut polls = Vec::new();
    let Some(app) = Provider::of_app(kind) else { return turn };
    for line in tail(file).unwrap_or_default().lines() {
        let Ok(said) = serde_json::from_str::<Value>(line) else { continue };
        match app {
            Provider::Claude => claude(&mut turn, line, &said),
            Provider::Codex => codex(&mut turn, &mut polls, &said),
            Provider::Google => google(&mut turn, &said),
        }
    }
    // Codex is not woken by what runs on after its turn.
    if app == Provider::Codex && !turn.open {
        turn.beside.clear();
    }
    turn
}

/// Changes with all that the app writes down, a subagent's too.
fn written(file: &Path) -> String {
    let stamp = |file: &Path| fs::metadata(file).ok().map(|found| (found.len(), found.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |at| at.as_nanos())));
    let subagents = file.with_extension("").join("subagents");
    let latest = fs::read_dir(subagents).into_iter().flatten().flatten().filter_map(|entry| stamp(&entry.path())).map(|(_, at)| at).max();
    format!("{:?} {latest:?}", stamp(file))
}

/// Seconds that stand still while the computer sleeps.
fn awake() -> f64 {
    let mut at = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut at) };
    let at = at.tv_sec as f64 + at.tv_nsec as f64 / 1e9;
    // Only the build that the tests run has this: they cannot wait that long.
    #[cfg(feature = "for-tests")]
    let at = at + std::env::var("AGENT_TEST_LATER").ok().and_then(|said| said.parse::<f64>().ok()).unwrap_or(0.0);
    at
}

#[derive(PartialEq, Clone, Copy)]
enum Stuck {
    /// Its turn is open, and nothing runs in it.
    Hangs,
    /// Its turn has ended, and left work that only it can do.
    Left,
}

/// What one look found of a lead.
struct Found {
    stuck: Option<Stuck>,
    /// Seconds without a sign of life.
    quiet: f64,
    thread: Value,
    seen: Value,
    /// Still worth looking at.
    watched: bool,
}

fn look_at(caller: &Caller, note: &Value, daemon: &str) -> Option<Found> {
    let repo = Repo::open(caller).ok()?;
    let book = repo.read().ok()?;
    let unfinished = book.list("tasks").iter().any(|task| !matches!(task.str("state"), "accepted" | "dropped") && !(task.str("state") == "asking" && task.is("only")) && !crate::control::not_begun(&book, task));
    let in_t3 = !note.str("thread").is_empty();
    let closed = !in_t3 && repo::began(note.int("pid") as i32) != Some(note.int("began"));
    let mut found = Found { stuck: None, quiet: 0.0, thread: Value::Null, seen: note["seen"].clone(), watched: unfinished && !closed };
    if !found.watched {
        return Some(found);
    }
    let file = Path::new(note.str("file"));
    let turn = (!note.str("file").is_empty()).then(|| turn(note.str("kind"), file));
    let show = || titles::with_server(caller, |server| server.thread(note.str("thread")));
    // With no file, only T3 knows of a sign of life.
    let mut sign = format!("{} {}", note.num("at"), written(file));
    if turn.is_none() {
        found.thread = show()?;
        sign = format!("{sign} {} {}", found.thread.str("status"), found.thread.str("updatedAt"));
    }
    // Who just began to look has seen nothing yet.
    if found.seen.str("daemon") != daemon || found.seen.str("sign") != sign {
        found.seen = json!({"daemon": daemon, "sign": sign, "since": awake()});
    }
    found.quiet = awake() - found.seen.num("since");
    if book.is("paused") || found.quiet < HANGS {
        return Some(found);
    }
    let mut stuck = match &turn {
        None => Some(Stuck::Left),
        Some(turn) if !turn.seen || !turn.beside.is_empty() => None,
        Some(turn) if turn.open => turn.calls.is_empty().then_some(Stuck::Hangs),
        Some(turn) => (!turn.stopped).then_some(Stuck::Left),
    };
    if in_t3 && stuck.is_some() {
        if found.thread.is_null() {
            found.thread = show()?;
        }
        let thread = &found.thread;
        let running = matches!(thread.str("status"), "running" | "preparing" | "waiting");
        let away = ["archived", "settled", "snoozed"].iter().any(|key| thread[*key] == true);
        if away || thread.int("pendingRequestCount") > 0 || thread.str("status") == "interrupted" {
            stuck = None;
        } else if stuck == Some(Stuck::Hangs) && !running {
            stuck = Some(Stuck::Left); // T3 has ended the turn that the file leaves open.
        } else if stuck == Some(Stuck::Left) && running {
            stuck = None;
        }
    }
    if stuck == Some(Stuck::Left) && (found.quiet < GONE || !crate::steps::owed(&repo, &book).ok()?) {
        stuck = None;
    }
    found.stuck = stuck;
    Some(found)
}

fn warn(caller: &Caller, file: &Path, note: &Value, found: &Found, tried: &str) {
    let project = Path::new(note.str("repo"));
    let name = project.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let since = problems::minute(now() - found.quiet);
    let how = if found.stuck == Some(Stuck::Hangs) { "its turn is open, and nothing runs in it" } else { "its turn has ended, and there is work that only it can do" };
    let title = if found.thread.is("title") { format!(", thread \"{}\"", found.thread.str("title")) } else { String::new() };
    let wrong = format!("The lead of {name} ({}{title}) has done nothing since {since}: {how}.{tried}", project.display());
    let todo = "Open that thread and send it anything, or stop its turn and send \"agent task\".".to_string();
    let say = format!("\u{26a0}\u{fe0f} LEAD STUCK: {name}. {wrong}\nWhat to do: {todo}");
    let _ = noted(caller, file, |note| {
        note["told"] = true.into();
        note["say"] = say.into();
        note["seen"] = found.seen.clone();
    });
    if !note.str("thread").is_empty() {
        let _ = problems::stuck(caller, project, Some((&wrong, &todo)));
        titles::with_server(caller, |server| problems::warn(server, note.str("thread")));
    }
}

/// Stops a turn that hangs, and sends one message. Same thread, same model, same settings.
fn start_again(caller: &Caller, note: &Value, found: &Found) -> bool {
    let thread = note.str("thread");
    let minutes = (found.quiet / 60.0) as i64;
    let why = if found.stuck == Some(Stuck::Hangs) {
        format!("you did nothing for {minutes} minutes, so your turn was started again.")
    } else {
        format!("your turn ended {minutes} minutes ago, and there is work that only you can do.")
    };
    let message = format!("From the harness: {why} Run `agent task` and go on.");
    let done = titles::with_server(caller, |server| {
        if found.stuck == Some(Stuck::Hangs) {
            // What waits in its queue starts at once, and this message comes after it.
            server.dispatch(json!({"type": "run.interrupt", "threadId": thread, "runId": found.thread.str("activeRunId")}))?;
        }
        server.command(&["thread", "send", thread, &message])
    });
    done.is_some()
}

fn one(caller: &Caller, file: &Path, daemon: &str) -> Option<bool> {
    let note = read(file);
    let project = PathBuf::from(note.str("repo"));
    if !project.join(".git").exists() {
        let _ = fs::remove_file(file);
        return Some(false);
    }
    let own = caller.in_folder(&project).ok()?;
    let found = look_at(&own, &note, daemon)?;
    // A sign of life after it was told of, or nothing left to do: all is well again.
    let well = note.is("told") && (!found.watched || found.seen["since"] != note["seen"]["since"]);
    noted(caller, file, |kept| {
        kept["seen"] = found.seen.clone();
        if well {
            if let Some(kept) = kept.as_object_mut() {
                kept.shift_remove("told");
            }
        }
    })
    .ok()?;
    if well {
        let _ = problems::stuck(caller, &project, None);
        if !note.str("thread").is_empty() {
            titles::with_server(&own, |server| problems::warn(server, note.str("thread")));
        }
    }
    if note.is("told") || found.stuck.is_none() {
        return Some(found.watched || note.is("told") && !well);
    }
    // Once more, directly before anything is done.
    let note = read(file);
    let found = look_at(&own, &note, daemon)?;
    if found.stuck.is_none() {
        return Some(true);
    }
    if note.str("thread").is_empty() {
        warn(&own, file, &note, &found, "");
    } else if now() - note["restart"].num("at") < AGAIN {
        warn(&own, file, &note, &found, " The harness started it again once, and that did not help.");
    } else {
        // Noted first, so it is never done twice.
        noted(caller, file, |kept| {
            kept["restart"] = json!({"at": now()});
            kept["seen"]["since"] = awake().into();
        })
        .ok()?;
        if !start_again(&own, &note, &found) {
            warn(&own, file, &note, &found, " The harness could not start it again.");
        }
    }
    Some(true)
}

/// `agent __watch`: one look at every noted lead. True while one stays to be looked at.
pub fn look(caller: &Caller) -> bool {
    // Two looks at once would start a lead twice.
    let Some(_lock) = lock(caller, "look.lock", false) else { return true };
    // Another daemon, or none before, has seen nothing: after a restart all is counted anew.
    let above = unsafe { libc::getppid() };
    let daemon = format!("{above} {}", repo::began(above).unwrap_or_default());
    crate::copies::disk::look(caller);
    let mut watched = false;
    for entry in fs::read_dir(folder(&caller.home())).into_iter().flatten().flatten() {
        if entry.path().extension().is_some_and(|end| end == "json") {
            watched |= one(caller, &entry.path(), &daemon).unwrap_or(false);
        }
    }
    watched
}
