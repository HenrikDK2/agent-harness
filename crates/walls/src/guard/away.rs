//! In a Claude cloud session each worker gets a cloud machine of its own: the lead's call of the harness's own start
//! line is rewritten, once `agent __away` has put the task on origin. And the lead's `agent task wait` is made to run in
//! the background, as long as the app lets it, which also a `done` or `proof` gets that already runs there.

use super::home;
use super::models::Verdict;
use super::rules;
use crate::json::Value;
use agent_base::provider::Provider;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The app ends a hook after 10 seconds (`hooks::hook`), so all of this stays well inside that.
const SEND: Duration = Duration::from_millis(7000);
const SHORT: Duration = Duration::from_millis(1500);
/// A second start of a task that no call confirmed within this long means that the app does not know `remote`.
const JUST: f64 = 600.0;
/// The longest the app lets a background command run.
const WAIT: u64 = 7_200_000;
/// What the app answers a start of a cloud session with.
const STARTED: &[u8] = b"Started a cloud session";

fn text<'a>(from: &'a Value, name: &str) -> Option<&'a str> {
    from.get(name).and_then(Value::str).and_then(|text| std::str::from_utf8(text).ok()).filter(|text| !text.is_empty())
}

fn pattern(pattern: &str) -> regex::Regex {
    regex::Regex::new(pattern).expect("a fixed pattern")
}

/// A folder as a shell word, without its quotes.
fn plain(word: &str) -> String {
    word.trim_matches(['\'', '"']).replace("'\"'\"'", "'")
}

/// The harness's own start line, and nothing else: (folder, `agent` as written there, task, `--why ...` or "").
fn start_line(prompt: &str) -> Option<(Option<String>, String, String, String)> {
    let line = pattern(r#"^\s*Do what this prints: (?:cd ('[^\n]*?'|"[^"\n]*"|[^\s'"]+) && )?('(?:[^'\n]*/)?agent'|(?:[^\s']*/)?agent) task start (\d+)(?: --why ("[^"\n]*"|'[^'\n]*'))?\s*$"#);
    let found = line.captures(prompt)?;
    let why = found.get(4).map_or("", |why| why.as_str());
    Some((found.get(1).map(|folder| plain(folder.as_str())), found[2].to_string(), found[3].to_string(), why.to_string()))
}

/// A judge, a scout or another that only looks: not a worker.
fn no_worker(input: &Value, app: Provider) -> bool {
    text(input, app.kind_field()).is_some_and(|kind| app.look_kinds().contains(&kind))
        || text(input, "prompt").is_some_and(|prompt| pattern(r#"^\s*Do what this prints: [^\n]*agent'? task judge\b"#).is_match(prompt))
}

/// Whether this command is only the lead's `agent task wait`.
fn only_waits(command: &str) -> bool {
    let word = r#"(?:'[^']*'|"[^"]*"|[^\s;&|'"]+)+"#;
    let before = format!(r"(?:cd\s+{word}\s*(?:&&|;)\s*|export\s+PATH={word}\s*(?:&&|;)\s*|PATH={word}\s+)*");
    pattern(&format!(r"^\s*{before}'?(?:[^\s;&|']*/)?agent'?\s+task\s+wait\s*$")).is_match(command)
}

/// Whether one of the commands in this one calls `agent task done` or `agent task proof`. Words in quotes are no call.
fn hands_in(command: &str) -> bool {
    let Ok((commands, _)) = rules::commands(command, 0) else { return false };
    commands.iter().any(|words| {
        let mut said = rules::without_wrappers(words).iter().map(|word| word.1.as_deref().unwrap_or(&word.0));
        let program = said.next().unwrap_or_default().trim_matches(['\'', '"']);
        program.rsplit('/').next() == Some("agent") && said.next() == Some("task") && matches!(said.next(), Some("done" | "proof"))
    })
}

/// What a command gets on top, in Claude, which ends a background command after 30 minutes: the lead's own wait runs
/// there as long as it may, and so does a `done` or `proof` that is there already, as it can stand in line for a build.
pub(super) fn waits_long(given: &Value, app: Provider, command: &[u8], new: &mut Value) {
    let Some(command) = std::str::from_utf8(command).ok().filter(|_| app == Provider::Claude) else { return };
    if given.get("agent_id").is_none() && only_waits(command) {
        new.set("run_in_background", Value::Bool(true));
    } else {
        let long = match new.get("timeout") {
            Some(Value::Int(raw)) => raw.parse::<u64>().is_ok_and(|set| set >= WAIT),
            _ => false,
        };
        if long || !new.get("run_in_background").is_some_and(Value::truthy) || !hands_in(command) {
            return;
        }
    }
    new.set("timeout", Value::Int(WAIT.to_string()));
}

/// `agent __away WORDS` in this folder, ended with all it started when it takes too long. Its line.
fn ask(folder: &Path, words: &[&str], patience: Duration) -> Option<String> {
    let mut command = Command::new(std::env::current_exe().ok()?);
    command.arg("__away").args(words).current_dir(folder).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0);
    let mut child = command.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let (send, heard) = mpsc::channel();
    std::thread::spawn(move || {
        let mut all = String::new();
        let _ = out.read_to_string(&mut all);
        let _ = send.send(all);
    });
    let said = heard.recv_timeout(patience).ok();
    if said.is_none() {
        unsafe { libc::killpg(child.id() as i32, libc::SIGKILL) };
    }
    let _ = child.wait();
    said.and_then(|all| all.lines().next().map(str::to_string))
}

/// Where this machine notes that the app of this session cannot start a cloud session for a helper.
fn note_of(given: &Value) -> PathBuf {
    let session = std::env::var("CLAUDE_CODE_REMOTE_SESSION_ID").ok().filter(|id| !id.is_empty()).or_else(|| text(given, "session_id").map(str::to_string)).unwrap_or_default();
    let plain: String = session.chars().filter(|c| c.is_ascii_alphanumeric() || "_-".contains(*c)).take(100).collect();
    home().join(".local/state/agent-harness").join(format!("no-remote-{plain}"))
}

/// What the session's file says came of this call: nothing, or whether it started a cloud session, and where.
fn came_of(given: &Value, call: &str) -> Option<Result<String, ()>> {
    let lines = std::fs::read(text(given, "transcript_path")?).ok()?;
    let mark = format!("\"tool_use_id\":\"{call}\"");
    let line = lines.split(|&c| c == b'\n').rfind(|line| memchr::memmem::find(line, mark.as_bytes()).is_some())?;
    if memchr::memmem::find(line, STARTED).is_none() {
        return Some(Err(()));
    }
    let url = pattern(r"https://claude\.ai/code/session_[A-Za-z0-9_]+");
    Some(Ok(url.find(&String::from_utf8_lossy(line)).map_or_else(String::new, |found| found.as_str().to_string())))
}

/// Whether this is the lead of a Claude cloud session starting a helper.
fn lead_starts(given: &Value, app: Provider) -> bool {
    app == Provider::Claude
        && std::env::var_os("CLAUDE_CODE_REMOTE").is_some_and(|said| said == "true")
        && matches!(text(given, "tool_name"), Some("Agent" | "Task"))
        && given.get("agent_id").is_none()
        && crate::room::throwaway()
}

/// A lead that writes its own start for another machine leaves that machine without the task. `listed`: the session is
/// in a project with a list of tasks.
pub(super) fn refuses(given: &Value, app: Provider, listed: bool) -> Option<&'static str> {
    let input = given.get("tool_input").filter(|_| listed && lead_starts(given, app))?;
    let prompt = text(input, "prompt").unwrap_or_default();
    if start_line(prompt).is_some() || no_worker(input, app) {
        return None;
    }
    let names = || pattern(r#"agent['"]?\s+task\s+start\s+\d"#).is_match(prompt) && !note_of(given).exists();
    (text(input, "isolation") == Some("remote") || names())
        .then_some("Not started: send a worker only the line `agent task` gave for it, without isolation; its own machine comes by itself.")
}

/// The call as it is to run, and a line for the lead. `verdict`: what the models already made of it.
pub(super) fn judge(given: &Value, app: Provider, cwd: &Path, verdict: Option<Verdict>) -> (Option<Verdict>, Option<String>) {
    let ordinary = |verdict| (verdict, None);
    if matches!(verdict, Some(Verdict::Deny(_))) || !lead_starts(given, app) {
        return ordinary(verdict);
    }
    let input = match &verdict {
        Some(Verdict::Swap(new)) => Some(new),
        _ => given.get("tool_input"),
    };
    let Some((input, (folder, program, id, why))) = input.and_then(|input| Some((input, start_line(text(input, "prompt")?)?))) else { return ordinary(verdict) };
    let folder = folder.map_or_else(|| cwd.to_path_buf(), |folder| cwd.join(folder));
    let note = note_of(given);
    if note.exists() {
        return ordinary(verdict);
    }
    let call = text(given, "tool_use_id").unwrap_or("-");
    let asked = plain(&why);
    let mut words = vec!["send", id.as_str(), call];
    words.extend((!asked.is_empty()).then_some(asked.as_str()));
    let began = Instant::now();
    let said = ask(&folder, &words, SEND);
    let here = |reason: &str| Some(format!("Task {id}: its worker runs on this machine, not on one of its own: {reason}."));
    let Some(said) = said else {
        ask(&folder, &["back", &id], SHORT.min(Duration::from_millis(9000).saturating_sub(began.elapsed())));
        return (verdict, here("putting it on origin took too long"));
    };
    let (kind, rest) = said.split_once(' ').unwrap_or((&said, ""));
    match kind {
        "sent" => {
            let why = if why.is_empty() { String::new() } else { format!(" --why {why}") };
            let mut new = input.clone();
            new.set("isolation", Value::text("remote"));
            new.set("prompt", Value::text(format!("Do what this prints: {program} task start {id}{why} --from {rest}")));
            (Some(Verdict::Swap(new)), None)
        }
        "already" => {
            let mut parts = rest.split(' ');
            let (first, at) = (parts.next().unwrap_or("-"), parts.next().and_then(|at| at.parse::<f64>().ok()).unwrap_or(0.0));
            let asked = parts.next() == Some("1");
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |since| since.as_secs_f64());
            match came_of(given, first) {
                Some(Ok(url)) => {
                    if !url.is_empty() {
                        ask(&folder, &["url", &id, &url], SHORT);
                    }
                    let url = if url.is_empty() { String::new() } else { format!(" ({url})") };
                    (Some(Verdict::Deny(format!("Not started: a cloud session already works on task {id}{url}. End your turn."))), None)
                }
                Some(Err(())) => {
                    let _ = note.parent().map(std::fs::create_dir_all);
                    let _ = std::fs::write(&note, "");
                    ask(&folder, &["back", &id], SHORT);
                    (verdict, here("this app started no cloud session for it, so from now on workers run here"))
                }
                // The session's file may lag, or two calls were sent at once: put off once before a second worker starts.
                None if asked => {
                    ask(&folder, &["back", &id], SHORT);
                    (verdict, here("no cloud session was seen for it"))
                }
                None if now - at < JUST => {
                    ask(&folder, &["asked", &id], SHORT);
                    (Some(Verdict::Deny(format!("Not started: task {id} is being started. No cloud session came of it? Send the line once more."))), None)
                }
                None => (Some(Verdict::Deny(format!("Not started: task {id} is on another machine already. Is that one gone? agent task stuck {id} \"WHY\" --ended"))), None),
            }
        }
        "no" => (verdict, here(rest)),
        _ => (verdict, here("the harness could not put it on origin")),
    }
}
