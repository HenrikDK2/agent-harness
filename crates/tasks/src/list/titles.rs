//! The threads of workers and judges in an app that lists them, as T3 Code does, so the user can follow along. The
//! harness names a thread for its work, and takes it off the active list when that work is over. Only threads that an
//! agent started, never the lead's.
//!
//! The daemon does T3's part, waited for by nobody: `agent __titles name THREAD TITLE`, `settle THREAD...` or
//! `warn LEAD` (the harness's one warning thread). It goes
//! through the `t3` of the running app, and for the name, which that has no command for, through the server's own socket
//! on this computer, with a sign-in of one minute that is ended at once. What T3 refuses or answers in a new form is
//! tried once more, and then noted. While that note stands, it is tried again once a day.

use serde_json::{json, Value};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Seek, Write};
use std::net::TcpStream;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use super::open::{ended, temporary};
use super::repo::Fields;
use super::workflows::kind;
use super::Caller;

const DAY: Duration = Duration::from_secs(24 * 3600);
/// Before the second try: a busy T3 refuses once.
const PAUSE: Duration = Duration::from_secs(3);

pub(crate) fn listed(caller: &Caller) -> bool {
    !caller.var("T3CODE_THREAD_ID").is_empty()
}

/// `[Fix] The door sticks`. No task number, as those grow long: nothing finds a thread by its name.
pub(crate) fn title(task: &Value) -> String {
    format!("[{}] {}", capital(&kind(task)), said(task))
}

pub(crate) fn judge_title(task: &Value) -> String {
    format!("[Judge] {}", said(task))
}

/// A name has at most this many characters.
pub(crate) const MOST_NAME: usize = 40;
/// Where a thought goes on: what can be left out from there when the whole is too long.
const JOINS: [&str; 17] = [" and ", " with ", " without ", " from ", " when ", " while ", " because ", " that ", " which ", " so ", " by ", " on ", " in ", " for ", " to ", " under ", " through "];
/// No name ends in one of these.
const SMALL: [&str; 30] = ["a", "an", "the", "of", "to", "and", "or", "with", "for", "in", "on", "at", "is", "are", "be", "should", "it", "its", "their", "my", "your",
    "this", "that", "than", "as", "by", "from", "but", "not", "no"];

/// What the task is about: the name the lead gave it, else the start of its brief's goal, else of the user's words.
pub(crate) fn said(task: &Value) -> String {
    if !task.str("name").is_empty() {
        return task.str("name").to_string();
    }
    let goal = task.str("brief").lines().find_map(|line| line.trim_start_matches(|c: char| !c.is_alphanumeric()).strip_prefix("Goal")?.split_once(':'));
    let goal = goal.map_or("", |(_, rest)| rest.trim_start_matches(|c: char| !c.is_alphanumeric()));
    let first = if goal.is_empty() { task.strs("words").first().copied().unwrap_or("").trim().split('\n').next().unwrap_or("") } else { goal };
    first_thought(first)
}

pub(crate) fn plain(words: &str) -> String {
    words.replace('"', "'").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Up to the first comma, full stop or "so that", within a name's length.
fn first_thought(words: &str) -> String {
    let whole = plain(words);
    let mut rest = whole.as_str();
    let thought = loop {
        let stop = rest.char_indices().find(|&(at, c)| {
            let after = &rest[at + c.len_utf8()..];
            matches!(c, ',' | ';' | ':' | '.' | '?' | '!') && (after.is_empty() || after.starts_with(' ')) || [" so that ", " (", " - ", " \u{2014} "].iter().any(|mark| rest[at..].starts_with(mark))
        });
        let Some((at, c)) = stop else { break rest };
        let after = rest[at + c.len_utf8()..].trim_start();
        // One word before a comma, as "However", says nothing.
        if rest[..at].contains(' ') || after.is_empty() {
            break &rest[..at];
        }
        rest = after;
    };
    let fits = |part: &str| part.chars().count() <= MOST_NAME;
    let mut name = thought;
    if !fits(name) {
        let joined = JOINS.iter().flat_map(|join| thought.match_indices(join).map(|(at, _)| &thought[..at])).filter(|part| fits(part) && part.contains(' ')).max_by_key(|part| part.len());
        name = joined.unwrap_or_else(|| {
            let end = thought.char_indices().nth(MOST_NAME).map_or(thought.len(), |(at, _)| at);
            thought[..end].rfind(' ').map_or(&thought[..end], |space| &thought[..space])
        });
        while let Some((head, _)) = name.rsplit_once(' ').filter(|(_, last)| SMALL.contains(&last.to_lowercase().as_str())) {
            name = head;
        }
    }
    capital(name.trim_end_matches([' ', ',', '.', ';', ':', '-']))
}

fn capital(words: &str) -> String {
    let mut rest = words.chars();
    rest.next().map(|first| first.to_uppercase().chain(rest).collect()).unwrap_or_default()
}

// ---------------------------------------------------------------- in the harness: who gets which name, and when work is over

/// This agent took work. A subagent shares its thread's ID, so that thread is not its own to name.
/// What is to be done in T3 is returned, to send once the list is saved.
pub(crate) fn take(caller: &Caller, book: &mut Value, ids: &[i64], name: String, judge: bool) -> Option<Vec<String>> {
    let thread = caller.var("T3CODE_THREAD_ID").to_string();
    let lead = book.get("manager").is_none_or(|manager| manager.as_str() == Some(&thread));
    if thread.is_empty() || !caller.var("AGENT_ID").is_empty() || caller.var_os("AGENT_ROOM").is_some() || lead {
        return None;
    }
    if !book["threads"].is_object() {
        book["threads"] = json!({});
    }
    book["threads"][thread.as_str()] = json!({"ids": ids, "judge": judge});
    Some(vec!["name".into(), thread, name])
}

/// The threads at work on these tasks get the task's name of now.
pub(crate) fn renamed(book: &Value, ids: &[i64]) -> Vec<Vec<String>> {
    let Some(threads) = book.get("threads").and_then(Value::as_object) else { return Vec::new() };
    let at_work = |work: &Value| {
        let first = work.list("ids").first().and_then(Value::as_i64)?;
        let task = book.list("tasks").iter().find(|task| task.id() == first).filter(|_| ids.contains(&first))?;
        Some(if work.is("judge") { judge_title(task) } else { title(task) })
    };
    threads.iter().filter_map(|(thread, work)| Some(vec!["name".into(), thread.clone(), at_work(work)?])).collect()
}

/// For the lead: the threads whose work is over, to settle where T3 did not do that itself.
pub(crate) fn put_away(caller: &Caller, book: &mut Value) -> Option<Vec<String>> {
    if !listed(caller) || caller.var_os("AGENT_ROOM").is_some() {
        return None;
    }
    let states: Vec<(i64, String)> = book.list("tasks").iter().map(|task| (task.id(), task.str("state").to_string())).collect();
    let state = |id: i64| states.iter().find(|(each, _)| *each == id).map_or("dropped", |(_, state)| state.as_str());
    let done = |work: &Value| {
        let judge = work.is("judge");
        work.list("ids").iter().filter_map(Value::as_i64).all(|id| if judge { state(id) != "judging" } else { matches!(state(id), "accepted" | "dropped") })
    };
    let threads = book.get_mut("threads")?.as_object_mut()?;
    let over: Vec<String> = threads.iter().filter(|(_, work)| done(work)).map(|(thread, _)| thread.clone()).collect();
    for thread in &over {
        threads.shift_remove(thread);
    }
    let mut job = vec!["settle".to_string()];
    job.extend(over.into_iter().filter(|thread| thread != caller.var("T3CODE_THREAD_ID")));
    (job.len() > 1).then_some(job)
}

/// Hands the job to the daemon. Where there is none, a copy of this process does it, which nobody waits for.
pub(crate) fn apart(job: Vec<String>) {
    let mut args = vec![b"__titles".to_vec()];
    args.extend(job.into_iter().map(String::into_bytes));
    if agent_client::client::through_daemon(&args).is_some() {
        return;
    }
    if unsafe { libc::fork() } == 0 {
        unsafe { libc::setsid() };
        if let Ok(null) = fs::File::options().read(true).write(true).open("/dev/null") {
            for stream in 0..3 {
                unsafe { libc::dup2(null.as_raw_fd(), stream) };
            }
        }
        run(&[args.split_off(1)]);
        unsafe { libc::_exit(0) };
    }
}

// ---------------------------------------------------------------- toward T3

pub(crate) enum Fail {
    /// T3 is there, and does not do what it did.
    Refused,
    /// Or says it in another form.
    Form,
    /// No server, or a slow one. Nothing is said.
    Gone,
}

impl From<io::Error> for Fail {
    fn from(_: io::Error) -> Fail {
        Fail::Gone
    }
}

fn home(caller: &Caller) -> PathBuf {
    caller.home().join(".t3")
}

/// What the running server says of itself.
fn runtime(caller: &Caller) -> Result<Value, Fail> {
    serde_json::from_slice(&fs::read(home(caller).join("userdata/server-runtime.json"))?).map_err(|_| Fail::Form)
}

fn version(said: &Value) -> Option<String> {
    match said.get("serverVersion")? {
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

fn note(caller: &Caller) -> PathBuf {
    let caches = caller.var_os("XDG_CACHE_HOME").filter(|folder| !folder.is_empty()).map_or_else(|| caller.home().join(".cache"), |folder| caller.folder.join(folder));
    caches.join("agent-harness/t3-refused")
}

/// The version of T3 that refused, when that one still runs and no later try got through. Else empty.
pub(crate) fn refused(caller: &Caller) -> String {
    let noted = fs::read_to_string(note(caller)).unwrap_or_default();
    let running = runtime(caller).ok().and_then(|said| version(&said));
    running.filter(|running| *running == noted).unwrap_or_default()
}

pub(crate) struct Server<'a> {
    pub(crate) caller: &'a Caller,
    port: u16,
    program: [PathBuf; 2],
    /// The one sign-in for all names: its ID and its token.
    signed: Option<(String, String)>,
}

impl<'a> Server<'a> {
    /// The program and its files are those of the running process.
    fn new(caller: &'a Caller, said: &Value) -> Result<Server<'a>, Fail> {
        let (origin, pid) = (said["origin"].as_str().ok_or(Fail::Form)?, said["pid"].as_u64().ok_or(Fail::Form)?);
        let port = origin.strip_prefix("http://127.0.0.1:").ok_or(Fail::Gone)?.parse().map_err(|_| Fail::Form)?;
        let words = fs::read(format!("/proc/{pid}/cmdline"))?;
        let script = words.split(|&c| c == 0).filter_map(|word| std::str::from_utf8(word).ok()).find(|word| word.ends_with("/bin.mjs")).ok_or(Fail::Form)?;
        let program = [fs::read_link(format!("/proc/{pid}/exe"))?, PathBuf::from(script)];
        TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(5))?;
        Ok(Server { caller, port, program, signed: None })
    }

    pub(crate) fn command(&self, words: &[&str]) -> Result<Value, Fail> {
        let mut printed = temporary().map_err(|_| Fail::Gone)?;
        let mut command = self.caller.command(&self.program[0]);
        command.arg(&self.program[1]).args(words).arg("--base-dir").arg(home(self.caller)).env("ELECTRON_RUN_AS_NODE", "1");
        // What it prints on its errors can hold the sign-in, so it is never looked at.
        command.stdin(Stdio::null()).stdout(printed.try_clone()?).stderr(Stdio::null());
        let mut child = command.spawn()?;
        let Ok(Some(code)) = ended(&mut child, Duration::from_secs(30)) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Fail::Gone);
        };
        if code != 0 {
            return Err(Fail::Refused);
        }
        let mut text = Vec::new();
        printed.rewind()?;
        printed.read_to_end(&mut text)?;
        if text.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        Ok(serde_json::from_slice(&text).unwrap_or(Value::Null))
    }

    pub(crate) fn thread(&self, key: &str) -> Result<Value, Fail> {
        let mut said = self.command(&["thread", "show", key, "--json"])?;
        let thread = said.get_mut("thread").map(Value::take).filter(Value::is_object).ok_or(Fail::Form)?;
        if thread.get("createdBy").is_none() {
            return Err(Fail::Form);
        }
        Ok(thread)
    }

    pub(crate) fn rename(&mut self, key: &str, name: &str) -> Result<(), Fail> {
        self.dispatch(json!({"type": "thread.metadata.update", "threadId": key, "title": name}))
    }

    /// One command of the server's own, under the sign-in.
    pub(crate) fn dispatch(&mut self, mut command: Value) -> Result<(), Fail> {
        if self.signed.is_none() {
            let issued = self.command(&["auth", "session", "issue", "--scope", "orchestration:operate", "--ttl", "1m", "--label", "agent harness", "--json"])?;
            let part = |name: &str| issued[name].as_str().map(String::from).ok_or(Fail::Form);
            self.signed = Some((part("sessionId")?, part("token")?));
        }
        command["commandId"] = new_id()?.into();
        self.send(command)
    }

    /// One command over the server's WebSocket, and its answer.
    fn send(&self, command: Value) -> Result<(), Fail> {
        let Some((_, token)) = &self.signed else { return Err(Fail::Gone) };
        let limit = Duration::from_secs(15);
        let mut connection = TcpStream::connect_timeout(&([127, 0, 0, 1], self.port).into(), limit)?;
        connection.set_read_timeout(Some(limit))?;
        connection.set_write_timeout(Some(limit))?;
        let request = format!(
            "GET /ws?orchestrationProtocol=2 HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer {token}\r\n\r\n",
            self.port,
            base64(&random()?)
        );
        connection.write_all(request.as_bytes())?;
        let mut answer = BufReader::new(connection.try_clone()?);
        let mut line = String::new();
        answer.read_line(&mut line)?;
        if !line.contains(" 101 ") {
            return Err(Fail::Refused);
        }
        while {
            line.clear();
            answer.read_line(&mut line)? > 0 && !line.trim().is_empty()
        } {}
        let body = json!({"_tag": "Request", "id": "1", "tag": "orchestration.dispatchCommand", "payload": command, "headers": []}).to_string().into_bytes();
        let mask = random()?;
        let mut frame = vec![0x81];
        if body.len() < 126 {
            frame.push(0x80 | body.len() as u8);
        } else {
            frame.push(0x80 | 126);
            frame.extend((body.len() as u16).to_be_bytes());
        }
        frame.extend(&mask[..4]);
        frame.extend(body.iter().enumerate().map(|(at, byte)| byte ^ mask[at % 4]));
        connection.write_all(&frame)?;
        let mut text = Vec::new();
        loop {
            let mut head = [0u8; 2];
            if answer.read_exact(&mut head).is_err() {
                return Err(Fail::Refused);
            }
            let mut length = u64::from(head[1] & 0x7F);
            if length > 125 {
                let mut long = [0u8; 8];
                let size = if length == 126 { 2 } else { 8 };
                answer.read_exact(&mut long[8 - size..])?;
                length = u64::from_be_bytes(long);
            }
            let mut part = Vec::new();
            (&mut answer).take(length).read_to_end(&mut part)?;
            if head[0] & 0x0F > 2 {
                continue; // A ping or a close.
            }
            text.append(&mut part);
            if head[0] & 0x80 != 0 {
                let said: Value = serde_json::from_slice(&text).map_err(|_| Fail::Form)?;
                text.clear();
                let all = said.as_array().map_or_else(|| std::slice::from_ref(&said), Vec::as_slice);
                for each in all {
                    match each["_tag"].as_str() {
                        Some("Exit") if each["exit"]["_tag"] == "Success" => return Ok(()),
                        Some("Exit" | "Defect") => return Err(Fail::Refused),
                        _ => {}
                    }
                }
            }
        }
    }

    fn sign_out(&mut self) {
        if let Some((session, _)) = self.signed.take() {
            let _ = self.command(&["auth", "session", "revoke", &session]);
        }
    }
}

/// For a command, a message or a thread that the harness makes.
pub(crate) fn new_id() -> Result<String, Fail> {
    Ok(format!("agent-harness:{}", hex(&random()?)))
}

/// Whether the harness can tell the user through threads of its own.
pub(crate) fn threads(caller: &Caller) -> bool {
    listed(caller) && refused(caller).is_empty() && home(caller).join("userdata/server-runtime.json").exists()
}

/// Work with the running T3, then signed out. Nothing when there is none or it does not do it.
pub(crate) fn with_server<T>(caller: &Caller, work: impl FnOnce(&mut Server) -> Result<T, Fail>) -> Option<T> {
    let said = runtime(caller).ok()?;
    let mut server = Server::new(caller, &said).ok()?;
    let done = work(&mut server);
    server.sign_out();
    done.ok()
}

fn random() -> Result<[u8; 16], Fail> {
    let mut bytes = [0u8; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for part in bytes.chunks(3) {
        let number = part.iter().enumerate().fold(0u32, |all, (at, &byte)| all | u32::from(byte) << (16 - 8 * at));
        for at in 0..4 {
            text.push(if at <= part.len() { LETTERS[(number >> (18 - 6 * at)) as usize & 63] as char } else { '=' });
        }
    }
    text
}

fn one(server: &mut Server, job: &[String]) -> Result<(), Fail> {
    match job {
        [mode, key, name] if mode == "name" => {
            let thread = server.thread(key)?;
            // Never one that the user started.
            if thread["createdBy"] == "agent" && thread["title"].as_str().ok_or(Fail::Form)? != name {
                server.rename(key, name)?;
                let _ = fs::remove_file(note(server.caller));
            }
        }
        [mode, keys @ ..] if mode == "settle" => {
            for key in keys {
                let settled = server.thread(key).and_then(|thread| {
                    if thread["createdBy"] == "agent" && !thread["settled"].as_bool().ok_or(Fail::Form)? {
                        server.command(&["thread", "settle", key])?;
                    }
                    Ok(())
                });
                match settled {
                    Err(Fail::Refused) | Ok(()) => {} // One that is gone says nothing about T3.
                    Err(why) => return Err(why),
                }
            }
        }
        [mode, lead] if mode == "warn" => super::problems::warn(server, lead)?,
        _ => {}
    }
    Ok(())
}

/// Does these jobs, in this process. All their names go with one sign-in.
pub fn run(jobs: &[Vec<Vec<u8>>]) {
    let Ok(caller) = Caller::own() else { return };
    let Ok(said) = runtime(&caller) else { return };
    let Some(version) = version(&said) else { return };
    let lately = fs::metadata(note(&caller)).and_then(|found| found.modified()).is_ok_and(|at| at.elapsed().map_or(true, |age| age < DAY));
    if !refused(&caller).is_empty() && lately {
        return;
    }
    let jobs: Vec<Vec<String>> = jobs.iter().map(|job| job.iter().map(|word| String::from_utf8_lossy(word).into_owned()).collect()).collect();
    let work = || {
        Server::new(&caller, &said).and_then(|mut server| {
            let done = jobs.iter().try_for_each(|job| one(&mut server, job));
            server.sign_out();
            done
        })
    };
    let mut done = work();
    if matches!(done, Err(Fail::Refused | Fail::Form)) {
        std::thread::sleep(PAUSE);
        done = work();
    }
    if matches!(done, Err(Fail::Refused | Fail::Form)) {
        let note = note(&caller);
        let _ = note.parent().map(fs::create_dir_all);
        let _ = fs::write(&note, version);
    }
}
