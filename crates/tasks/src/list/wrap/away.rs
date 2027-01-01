//! A task whose worker is on another machine. It goes there as a branch of origin that holds the task's own entry on
//! top of main, and comes back as a branch that holds a record on top of the work. What comes back is foreign data.
//! Nothing is ever forced: a name that is taken gets a number behind it.
//!
//! Origin may be public, so all but the work itself is sealed (AES-128-GCM) with a key of its own for each sending,
//! which travels in the worker's prompt and is kept in the two lists, never in anything pushed or written to a log.

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_128_GCM, NONCE_LEN};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use super::files::{secret_text, tree_of};
use super::save::{commit, named_files, named_in, unpushable, PUSH};
use super::{base, path_text};
use crate::repo::{decode, event, failures, find, find_mut, git, git_with, now, short, Fields, Repo, CONFIG, ONLY};
use crate::{stop, Args, Caller, Result};

/// The folder of the branch's tree that holds the entry, or the record.
const FOLDER: &str = ".agent-task";
/// Whom the worker's list names as its manager: nobody here.
const LEAD: &str = "lead@away";
/// What a picture that came along is called in a record.
const PICTURE: &str = "picture:";
/// Seconds that one talk with origin may take, when an agent waits for a command that did not ask for it.
const LOOK: u64 = 20;
/// The same within the hook of a start, which the app ends after 10 seconds.
const SEND: u64 = 4;
/// Without anything back for this long, the lead looks once.
const LONG: f64 = 3.0 * 3600.0;
const LARGEST: u64 = 20_000_000;

/// git that talks to origin and is ended after `seconds`, with all that it started. None: it did not finish.
fn limited(repo: &Repo, args: &[&str], seconds: u64) -> Option<(bool, String, String)> {
    let mut command = repo.caller.command(std::ffi::OsStr::new("git"));
    command.args(args).current_dir(base(repo)).env("GIT_TERMINAL_PROMPT", "0");
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let mut child = command.spawn().ok()?;
    let pipes = (child.stdout.take()?, child.stderr.take()?);
    let read = |mut pipe: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut all = Vec::new();
            let _ = pipe.read_to_end(&mut all);
            decode(&all)
        })
    };
    let (out, err) = (read(Box::new(pipes.0)), read(Box::new(pipes.1)));
    let ended = crate::checks::pidfd(child.id() as i32);
    let done = ended.as_ref().is_some_and(|ended| crate::checks::poll(&[ended.as_raw_fd()], (seconds * 1000) as i32)[0]);
    if !done {
        unsafe { libc::killpg(child.id() as i32, libc::SIGKILL) };
    }
    let status = child.wait().ok()?;
    // Also what git started holds the pipes, so they are read to the end only when it ended by itself.
    done.then(|| (status.success(), out.join().unwrap_or_default(), err.join().unwrap_or_default()))
}

fn push(repo: &Repo, what: &str, to: &str, seconds: u64) -> std::result::Result<(), String> {
    let refspec = format!("{what}:refs/heads/{to}");
    let args = [&PUSH[..], &[refspec.as_str()]].concat();
    match limited(repo, &args, seconds) {
        Some((true, ..)) => Ok(()),
        Some((false, _, why)) => Err(short(why.trim(), 160)),
        None => Err("origin did not answer in time".into()),
    }
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    match SystemRandom::new().fill(&mut bytes) {
        Ok(()) => Ok(bytes),
        Err(_) => stop("this machine gives no random numbers"),
    }
}

fn sealer(key: &str) -> Option<LessSafeKey> {
    if key.len() != 32 || !key.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let bytes: Vec<u8> = (0..16).filter_map(|at| u8::from_str_radix(&key[2 * at..2 * at + 2], 16).ok()).collect();
    UnboundKey::new(&AES_128_GCM, &bytes).ok().map(LessSafeKey::new)
}

/// What a sealed file belongs to: the branch that holds it and what it is there.
fn belongs(branch: &str, role: &str) -> Aad<Vec<u8>> {
    Aad::from(format!("{branch}\n{role}").into_bytes())
}

/// The nonce, then the sealed data.
fn seal(key: &str, branch: &str, role: &str, data: &[u8]) -> Result<Vec<u8>> {
    let nonce = random::<NONCE_LEN>()?;
    let mut sealed = data.to_vec();
    let done = sealer(key).and_then(|key| key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), belongs(branch, role), &mut sealed).ok());
    match done {
        Some(()) => Ok([&nonce[..], &sealed].concat()),
        None => stop("it cannot be sealed"),
    }
}

/// None: not this key, not this place, or changed since.
fn unseal(key: &str, branch: &str, role: &str, data: &[u8]) -> Option<Vec<u8>> {
    let (nonce, sealed) = data.split_at_checked(NONCE_LEN)?;
    let mut sealed = sealed.to_vec();
    let length = sealer(key)?.open_in_place(Nonce::try_assume_unique_for_key(nonce).ok()?, belongs(branch, role), &mut sealed).ok()?.len();
    sealed.truncate(length);
    Some(sealed)
}

fn blob(repo: &Repo, data: &[u8]) -> Result<String> {
    let run = git_with(repo.caller, &["hash-object", "-w", "--stdin"], &base(repo), &[], Some(data))?;
    Ok(decode(&run.stdout).trim().to_string())
}

fn shown(repo: &Repo, object: &str) -> Result<Option<Vec<u8>>> {
    let run = git_with(repo.caller, &["cat-file", "blob", object], &base(repo), &[], None)?;
    Ok(run.status.success().then_some(run.stdout))
}

fn head(repo: &Repo, name: &str) -> Result<Option<String>> {
    super::sha(repo, name)
}

fn away(task: &Value) -> Option<&Value> {
    task.get("away").filter(|away| away.is_object())
}

/// Whether this task's worker is on another machine now.
pub fn is_away(task: &Value) -> bool {
    task.str("state") == "running" && away(task).is_some()
}

/// The tasks that are away now.
pub fn gone(book: &Value) -> Vec<&Value> {
    book.list("tasks").iter().filter(|task| is_away(task)).collect()
}

/// Where the lead looks at it, as far as is known.
pub fn place(task: &Value) -> String {
    match away(task).map_or("", |away| away.str("url")) {
        "" => format!("its cloud session (branch {})", away(task).map_or("", |away| away.str("branch"))),
        url => url.to_string(),
    }
}

/// The line for what cannot be stopped from here.
pub fn cannot_stop(task: &Value) -> String {
    let id = task.id();
    match away(task).map_or("", |away| away.str("url")) {
        "" => format!("Task {id} runs on another machine, which nothing here can stop: its result will be ignored."),
        url => format!("Task {id} runs on another machine: interrupt {url}. Its result will be ignored."),
    }
}

/// The task is no longer away. Its branches stay noted until it is over.
pub fn forget(task: &mut Value) {
    if let Some(task) = task.as_object_mut() {
        task.shift_remove("away");
    }
}

// ---------------------------------------------------------------- to the other machine

/// Why a task may not leave this machine: a file that only this machine has.
fn private(repo: &Repo, book: &Value, task: &Value) -> Result<Option<String>> {
    let only = json!({"tasks": [task], "always": book["always"], "goal": book["goal"]});
    let (wanted, _) = named_files(repo, &only);
    if let Some(file) = wanted.iter().next() {
        return Ok(Some(format!("it needs a file of this machine ({})", path_text(file))));
    }
    let mut said: Vec<&str> = ["words", "photos", "reference", "sent_pictures"].iter().flat_map(|key| task.strs(key)).collect();
    said.extend([task.str("brief"), task.str("proof")]);
    said.extend(book.strs("always"));
    let checkout = base(repo);
    let home = repo.caller.home();
    for text in said {
        if secret_text(text.as_bytes()) {
            return Ok(Some("its words hold what looks like a secret".into()));
        }
        for word in text.split([' ', '\n', '\t', '"', '\'', '`', '(', ')', ',', ':', '=']) {
            let word = word.trim_end_matches(['.', '?', '!', ';']);
            let path = match word.strip_prefix("~/") {
                Some(rest) => home.join(rest),
                None if word.starts_with('/') => PathBuf::from(word),
                None => checkout.join(word),
            };
            if !word.contains('/') || !path.is_file() {
                continue;
            }
            let Ok(inside) = path.strip_prefix(&checkout) else { return Ok(Some(format!("it names a file outside the project ({word})"))) };
            let name = path_text(inside);
            if git(repo.caller, &["ls-files", "--", &name], &checkout)?.is_empty() {
                return Ok(Some(format!("it names a file that git does not hold ({word})")));
            }
        }
    }
    let direct = repo.config().direct.clone();
    for folder in direct {
        if git_with(repo.caller, &["check-ignore", "-q", "--", &folder], &checkout, &[], None)?.status.success() {
            return Ok(Some(format!("the project's live files in {folder} are only here")));
        }
    }
    Ok(None)
}

/// The settings as the checkout has them, also when they are not committed.
fn settings(repo: &Repo) -> String {
    fs::read_to_string(base(repo).join(CONFIG)).unwrap_or_default()
}

/// What tells this list apart from others on the same origin.
fn list_code(repo: &Repo) -> Result<String> {
    if let Some(code) = repo.read()?.get("code").and_then(Value::as_str) {
        return Ok(code.to_string());
    }
    let seed = format!("{} {} {} {}", path_text(&repo.home), repo.caller.home().display(), now(), std::process::id());
    let code: String = blob(repo, seed.as_bytes())?.chars().take(8).collect();
    repo.change(|book| {
        if book.get("code").is_none() {
            book["code"] = code.clone().into();
        }
        Ok(book.str("code").to_string())
    })
}

/// The entry as the other machine gets it: nothing of this one.
fn entry(task: &Value) -> Value {
    let mut task = task.clone();
    if let Some(task) = task.as_object_mut() {
        for key in ["away", "away_branches", "slot", "live", "live_now", "waved", "stashes", "ignored", "brought", "made", "told_made", "rewrote", "kept", "sent", "behind", "copy"] {
            task.shift_remove(key);
        }
        task.insert("needs".into(), json!([]));
        task.insert("state".into(), "open".into());
    }
    task
}

pub enum Sent {
    Branch(String),
    /// It is away already: the call that sent it, when, and whether a second start was put off once.
    Already(String, f64, bool),
}

/// Put the task on origin and note it as away, or say why it stays here.
pub fn send(repo: &Repo, args: &Args, call: &str) -> Result<Sent> {
    let book = repo.read()?;
    let task = find(&book, &args.id)?.clone();
    if let Some(from) = book.get("away_from") {
        return stop(format!("this machine works on task {} of another list", from.text("task")));
    }
    if is_away(&task) {
        let away = &task["away"];
        return Ok(Sent::Already(away.str("call").into(), away.num("at"), away.is("asked")));
    }
    let id = task.id();
    if task.str("state") != "open" {
        return stop(format!("task {id} is {}", task.str("state")));
    }
    let failed: Vec<String> = failures(&task).into_iter().map(String::from).collect();
    if crate::wrap::held(&book, &task) {
        return stop("the project is wrapping up");
    }
    crate::start::may_start(repo, &book, &task, &failed, args, false)?;
    if git_with(repo.caller, &["remote", "get-url", "origin"], &base(repo), &[], None)?.status.code() != Some(0) {
        return stop("there is no origin");
    }
    if let Some(why) = private(repo, &book, &task)? {
        return stop(why);
    }
    let main = format!("refs/heads/{}", repo.main);
    let Some(tip) = head(repo, &main)? else { return stop(format!("there is no branch {}", repo.main)) };
    let work = match head(repo, &format!("refs/heads/agent-work/{id}"))? {
        Some(work) if !super::ancestor(repo, &work, &tip)? => Some(work),
        _ => None,
    };
    let known = git(repo.caller, &["for-each-ref", "--format=^%(objectname)", "refs/remotes/origin"], &base(repo))?;
    let mut range: Vec<String> = known.lines().map(String::from).collect();
    range.push(tip.clone());
    range.extend(work.clone());
    let url = git(repo.caller, &["remote", "get-url", "--push", "origin"], &base(repo))?;
    if let Some(bad) = unpushable(repo, &range, "", "in a commit that origin lacks,", &url)?.first() {
        return stop(format!("it cannot be pushed: {}", bad.line()));
    }
    let kept: Vec<Value> = book.strs("always").into_iter().map(Value::from).collect();
    let holds = json!({"id": id, "main": repo.main, "task": entry(&task), "always": kept, "always_for": book["always_for"], "goal": book["goal"], "config": settings(repo)});
    let used = task.list("away_branches").iter().filter(|name| name.as_str().is_some_and(|name| !name.contains("-back"))).count();
    let code = list_code(repo)?;
    let mut name = format!("claude/agent-task-{id}-{code}");
    if used > 0 {
        name = format!("{name}-t{}", used + 1);
    }
    let key: String = random::<16>()?.iter().map(|byte| format!("{byte:02x}")).collect();
    let sealed = seal(&key, &name, "task", &serde_json::to_vec(&holds)?)?;
    let tree = tree_of(repo, &[], &[(format!("{FOLDER}/task"), ("100644".into(), blob(repo, &sealed)?))])?;
    let parents: Vec<&str> = std::iter::once(tip.as_str()).chain(work.as_deref()).collect();
    let made = commit(repo, &tree, &parents, &format!("Task {id} for another machine"))?;
    if let Err(why) = push(repo, &made, &name, SEND) {
        return stop(format!("the push to origin failed: {why}"));
    }
    let live = crate::landing::live_edits(repo)?;
    let stashes = git(repo.caller, &["stash", "list", "--format=%H"], &repo.here)?;
    let why = args.why.clone().unwrap_or_default();
    repo.change(|book| {
        let own = find_mut(book, id)?;
        if own.str("state") != "open" {
            return stop(format!("task {id} is {} now", own.str("state")));
        }
        own["state"] = "running".into();
        own["slot"] = Value::Null;
        own["seen"] = now().into();
        own["sent"] = 0.into();
        own["read"] = own.list("words").len().into();
        own["proven"] = false.into();
        own["shaky"] = false.into();
        own["live"] = live.clone().into();
        own["live_now"] = live.into();
        own["stashes"] = stashes.split_whitespace().collect::<Vec<_>>().into();
        if own.list("brought").is_empty() {
            own["brought"] = json!([tip]);
        }
        own.list_mut("tries").push(json!({"who": format!("away:{name}"), "at": now(), "why": why, "model": "", "effort": ""}));
        own.list_mut("away_branches").push(name.clone().into());
        own["away"] = json!({"branch": name, "key": key, "at": now(), "base": tip, "call": call, "url": ""});
        event(book, "away", json!({"task": id}));
        Ok(())
    })?;
    Ok(Sent::Branch(format!("{name}:{key}")))
}

/// No worker came of that start: the task is open again, as it was.
pub fn back(repo: &Repo, id: &str) -> Result<()> {
    repo.change(|book| {
        let task = find_mut(book, id)?;
        if !is_away(task) {
            return Ok(());
        }
        task["state"] = "open".into();
        let tries = task.list("tries").len();
        task.list_mut("tries").truncate(tries.saturating_sub(1));
        forget(task);
        Ok(())
    })
}

/// `agent __away`: what the hook of a start asks. One line: `sent BRANCH:KEY`, `already CALL AT ASKED`, `no WHY`, `ok`.
pub fn hook(repo: &Repo, words: &[String]) -> Result<String> {
    let word = |at: usize| words.get(at).map_or("", String::as_str);
    let id = word(1);
    match word(0) {
        "send" => {
            let args = Args { id: id.into(), why: Some(word(3).to_string()).filter(|why| !why.is_empty()), ..Args::default() };
            Ok(match send(repo, &args, word(2))? {
                Sent::Branch(name) => format!("sent {name}"),
                Sent::Already(call, at, asked) => format!("already {} {at} {}", if call.is_empty() { "-" } else { &call }, i32::from(asked)),
            })
        }
        "back" => back(repo, id).map(|()| "ok".into()),
        "url" | "asked" => repo.change(|book| {
            let task = find_mut(book, id)?;
            if is_away(task) && word(0) == "url" {
                task["away"]["url"] = word(2).into();
            } else if is_away(task) {
                task["away"]["asked"] = true.into();
            }
            Ok("ok".into())
        }),
        _ => stop("unknown"),
    }
}

// ---------------------------------------------------------------- on the other machine

/// Whether this list is the one of a worker whose lead is on another machine.
pub fn here(book: &Value) -> Option<&Value> {
    book.get("away_from").filter(|from| from.is_object())
}

/// The one clone of the project: the caller's, or the only one in the caller's folder.
pub fn clone_of(caller: &Caller) -> Result<PathBuf> {
    let folder = &caller.folder;
    if folder.ancestors().any(|each| each.join(".git").exists()) {
        return Ok(folder.clone());
    }
    let found: Vec<PathBuf> = fs::read_dir(folder)?.flatten().map(|entry| entry.path()).filter(|path| path.join(".git").is_dir()).collect();
    match &found[..] {
        [one] => Ok(one.clone()),
        _ => stop(format!("Run this in the folder of the project: {} holds no single clone. Cannot? Report that and stop.", path_text(folder))),
    }
}

fn fits(name: &str, id: &str) -> bool {
    let Some(rest) = name.strip_prefix("claude/agent-task-").and_then(|rest| rest.strip_prefix(id)).and_then(|rest| rest.strip_prefix('-')) else { return false };
    let (code, number) = rest.split_once("-t").unwrap_or((rest, "1"));
    code.len() == 8 && code.bytes().all(|c| c.is_ascii_hexdigit()) && !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit())
}

/// `start ID --from BRANCH:KEY`, before the start itself: the list, main and the settings as the lead's machine has them.
pub fn set_up(repo: &Repo, id: &str, from: &str) -> Result<()> {
    const COPY: &str = "The key does not open this task: copy the line again exactly.";
    let (branch, key) = from.split_once(':').unwrap_or((from, ""));
    if !fits(branch, id) {
        return stop(format!("{branch} is no branch of task {id}: copy the line again exactly."));
    }
    if sealer(key).is_none() {
        return stop(COPY);
    }
    let old = if repo.file.exists() { Some(repo.read()?) } else { None };
    if let Some(book) = &old {
        let Some(from) = here(book) else {
            return stop("This project has a list of tasks of its own here, which this would replace. Report that and stop.");
        };
        if from.str("branch") == branch {
            return Ok(()); // Set up already: the start goes on in the kept copy.
        }
    }
    let cwd = base(repo);
    let fetched = limited(repo, &["-c", "fetch.fsckObjects=true", "fetch", "-q", "--no-tags", "origin", &format!("refs/heads/{branch}")], 120);
    if !fetched.as_ref().is_some_and(|fetched| fetched.0) {
        return stop(format!("The task cannot be fetched from origin ({}). Report that and stop.", fetched.map_or_else(String::new, |fetched| short(fetched.2.trim(), 200))));
    }
    let made = git(repo.caller, &["rev-parse", "FETCH_HEAD"], &cwd)?;
    let parents = git(repo.caller, &["rev-list", "--parents", "-n", "1", &made], &cwd)?;
    let parents: Vec<&str> = parents.split_whitespace().skip(1).collect();
    let none = || format!("{branch} holds no task. Report that and stop.");
    let (Some(sealed), Some(&tip)) = (shown(repo, &format!("{made}:{FOLDER}/task"))?, parents.first()) else { return stop(none()) };
    let Some(open) = unseal(key, branch, "task", &sealed) else { return stop(COPY) };
    let Ok(held) = serde_json::from_slice::<Value>(&open) else { return stop(none()) };
    let main = held.str("main").to_string();
    if held.text("id") != id || git_with(repo.caller, &["check-ref-format", "--branch", &main], &cwd, &[], None)?.status.code() != Some(0) {
        return stop(format!("{branch} holds no task {id}. Report that and stop."));
    }
    take_branch(repo, &main, tip)?;
    if let Some(work) = parents.get(1) {
        take_branch(repo, &format!("agent-work/{id}"), work)?;
    }
    let config = held.str("config");
    if !config.is_empty() && settings(repo) != config {
        fs::write(cwd.join(CONFIG), config)?;
    }
    fs::create_dir_all(&repo.home)?;
    fs::write(repo.home.join("main"), &main)?;
    let number: i64 = id.parse().unwrap_or(0);
    let mut task = entry(&held["task"]);
    task["id"] = number.into();
    task["brought"] = json!([tip]);
    if parents.get(1).is_some() {
        task["began"] = 0.into(); // What came along is the task's own work.
    }
    let (always, marks, goal) = (held.get("always").cloned(), held.get("always_for").cloned(), held.get("goal").cloned());
    repo.change(|book| {
        let mut new = json!({"next": number + 1, "paused": "", "tasks": [task], "events": [], "manager": LEAD});
        new["away_from"] = json!({"branch": branch, "key": key, "base": tip, "task": number});
        for (key, value) in [("always", always), ("always_for", marks), ("goal", goal)] {
            if let Some(value) = value.filter(|value| !value.is_null()) {
                new[key] = value;
            }
        }
        *book = new;
        Ok(())
    })
}

/// The branch `name` is at `tip`, and checked out where that is main. What it had beyond stays on a branch of its own.
fn take_branch(repo: &Repo, name: &str, tip: &str) -> Result<()> {
    let cwd = base(repo);
    let full = format!("refs/heads/{name}");
    let showing = git(repo.caller, &["branch", "--show-current"], &cwd)?;
    let main = !name.starts_with("agent-work/");
    let run = |args: &[&str]| -> Result<bool> { Ok(git_with(repo.caller, args, &cwd, &[], None)?.status.success()) };
    if let Some(had) = head(repo, &full)? {
        if had != tip {
            if !super::ancestor(repo, &had, tip)? {
                let free = crate::copies::unused(repo.caller, &format!("{name}-was"), &cwd)?;
                git(repo.caller, &["branch", &free, &had], &cwd)?;
            }
            if showing == name && !run(&["checkout", "-q", "--detach"])? {
                return stop(format!("{name} cannot be left to move it. Report that and stop."));
            }
            git(repo.caller, &["update-ref", &full, tip], &cwd)?;
        }
    } else {
        git(repo.caller, &["update-ref", &full, tip], &cwd)?;
    }
    if main && !run(&["checkout", "-q", name])? {
        return stop(format!("{name} cannot be checked out here: the folder has changes of its own. Report that and stop."));
    }
    Ok(())
}

/// The strings of a record with each picture of this machine in place of its path, and those pictures.
fn packed(repo: &Repo, value: &mut Value, pictures: &mut Vec<(String, PathBuf)>) {
    match value {
        Value::String(said) => {
            let mut found = BTreeSet::new();
            named_in(repo, &Value::from(said.as_str()), &mut found);
            for file in found {
                let path = path_text(&file);
                let name = match pictures.iter().find(|each| each.1 == file) {
                    Some(each) => each.0.clone(),
                    None => {
                        let plain: String = file.file_name().map_or_else(String::new, |name| name.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect());
                        let name = format!("{}-{}", pictures.len(), plain.trim_start_matches('.'));
                        pictures.push((name.clone(), file));
                        name
                    }
                };
                *said = said.replace(&path, &format!("{PICTURE}{name}"));
            }
        }
        Value::Array(all) => all.iter_mut().for_each(|each| packed(repo, each, pictures)),
        Value::Object(all) => all.values_mut().for_each(|each| packed(repo, each, pictures)),
        _ => {}
    }
}

/// What a record may say of the task. Anything else and the whole record is refused.
const FIELDS: [&str; 14] = ["finished", "message", "said", "left", "report", "after", "saw", "question", "only", "proof", "changed_proof", "proven", "shaky", "failed"];

/// Whether this task is handed in here and origin does not have it yet.
pub fn unsent(repo: &Repo, id: &str) -> Result<bool> {
    let book = repo.read()?;
    let ours = here(&book).filter(|from| from.is("unsent") && from.text("task") == id.split('.').next().unwrap_or(""));
    Ok(ours.is_some() && find(&book, id).is_ok_and(|task| task.str("state") != "running"))
}

/// Hand the task back to the lead's machine. Says what the worker does next.
pub fn hand_back(repo: &Repo) -> Result<()> {
    let book = repo.read()?;
    let Some(from) = here(&book) else { return Ok(()) };
    let id = from.int("task");
    let task = find(&book, id)?;
    let mut fields = Map::new();
    for key in FIELDS {
        if let Some(value) = task.get(key).filter(|value| !value.is_null()) {
            fields.insert(key.into(), value.clone());
        }
    }
    let last = task.list("tries").last().cloned().unwrap_or_default();
    if task.str("state") == "open" {
        // What `stuck` said: for a missing tool the try does not keep it.
        fields.insert("failed".into(), from.str("words").into());
    }
    let work = match head(repo, &format!("refs/heads/agent-work/{id}"))? {
        Some(work) => work,
        None => from.str("base").to_string(),
    };
    let mut record = json!({"id": id, "base": from.str("base"), "work": work, "state": task.str("state"), "task": fields, "model": last.str("model"), "effort": last.str("effort")});
    let mut pictures = Vec::new();
    packed(repo, &mut record, &mut pictures);
    pictures.retain(|(_, file)| fs::metadata(file).is_ok_and(|file| file.len() <= LARGEST));
    record["pictures"] = pictures.iter().map(|each| Value::from(each.0.as_str())).collect::<Vec<_>>().into();
    let record = serde_json::to_vec(&record)?;
    let (key, branch) = (from.str("key"), format!("{}-back", from.str("branch")));
    let mut failed = String::new();
    for number in 1..6 {
        let name = if number == 1 { branch.clone() } else { format!("{branch}-{number}") };
        // Sealed for the name it goes by, and the tree's names say nothing.
        let mut kept = vec![(format!("{FOLDER}/record"), ("100644".to_string(), blob(repo, &seal(key, &name, "record", &record)?)?))];
        for (at, (_, file)) in pictures.iter().enumerate() {
            let sealed = seal(key, &name, &format!("picture {}", at + 1), &fs::read(file)?)?;
            kept.push((format!("{FOLDER}/{}", at + 1), ("100644".into(), blob(repo, &sealed)?)));
        }
        let tree = tree_of(repo, &[], &kept)?;
        let made = commit(repo, &tree, &[&work], &format!("Task {id} handed back"))?;
        match push(repo, &made, &name, 120) {
            Ok(()) => {
                failed.clear();
                break;
            }
            Err(why) => failed = why,
        }
    }
    repo.change(|book| {
        book["away_from"]["unsent"] = (!failed.is_empty()).into();
        Ok(())
    })?;
    if !failed.is_empty() {
        return stop(format!("Not handed back: the push failed ({failed}). Run the same command again. Fails again? Tell your lead that."));
    }
    repo.caller.say(format!("Task {id} is handed in. Send ONE message now with the tool send_message, session_id \"@parent\": \"Task {id} is handed in: agent task\". Then stop."));
    Ok(())
}

// ---------------------------------------------------------------- back on the lead's machine

/// Whether there is anything on origin to look at or to delete.
pub fn pending(book: &Value) -> bool {
    here(book).is_none()
        && book.list("tasks").iter().any(|task| is_away(task) || !task.list("away_branches").is_empty() && matches!(task.str("state"), "accepted" | "dropped"))
}

/// Look at origin once for all that is away: take in what came back, and delete the branches of what is over.
pub fn take_back(repo: &Repo) -> Result<()> {
    let book = repo.read()?;
    if !pending(&book) {
        return Ok(());
    }
    let listed = limited(repo, &["ls-remote", "origin", "refs/heads/claude/agent-task-*"], LOOK);
    let Some((true, listed, _)) = listed else { return Ok(()) };
    let refs: Vec<(&str, &str)> = listed.lines().filter_map(|line| line.split_once('\t')).map(|(sum, name)| (name.trim_start_matches("refs/heads/"), sum)).collect();
    for task in gone(&book) {
        let back = format!("{}-back", task["away"].str("branch"));
        let number = |name: &str| if name == back { Some(1) } else { name.strip_prefix(&back)?.strip_prefix('-')?.parse::<u32>().ok() };
        let Some((name, sum)) = refs.iter().filter(|each| number(each.0).is_some()).max_by_key(|each| number(each.0)) else { continue };
        if task["away"].str("refused") == *sum {
            continue;
        }
        let id = task.id();
        let full = format!("refs/heads/{name}");
        let fetched = limited(repo, &["-c", "fetch.fsckObjects=true", "fetch", "-q", "--no-tags", "origin", &full], LOOK);
        if !fetched.is_some_and(|fetched| fetched.0) {
            continue;
        }
        if let Err(why) = apply(repo, task, name, sum) {
            repo.change(|book| {
                let own = find_mut(book, id)?;
                if is_away(own) {
                    own["away"]["refused"] = (*sum).into();
                }
                Ok(())
            })?;
            repo.caller.say(format!("What came back for task {id} was not taken: {why}. To start it anew: agent task stuck {id} \"WHY\" --ended"));
        } else {
            repo.change(|book| {
                find_mut(book, id)?.list_mut("away_branches").push((*name).into());
                Ok(())
            })?;
        }
    }
    delete_over(repo, &refs)
}

fn delete_over(repo: &Repo, refs: &[(&str, &str)]) -> Result<()> {
    let book = repo.read()?;
    let over: Vec<&Value> = book.list("tasks").iter().filter(|task| !task.list("away_branches").is_empty() && matches!(task.str("state"), "accepted" | "dropped")).collect();
    if over.is_empty() {
        return Ok(());
    }
    let ours: Vec<String> = over.iter().flat_map(|task| task.strs("away_branches")).filter(|name| name.starts_with("claude/agent-task-")).map(String::from).collect();
    let there: BTreeSet<&String> = ours.iter().filter(|name| refs.iter().any(|each| each.0 == name.as_str())).collect();
    if !there.is_empty() {
        let specs: Vec<String> = there.iter().map(|name| format!(":refs/heads/{name}")).collect();
        let mut args = PUSH.to_vec();
        args.extend(specs.iter().map(String::as_str));
        if !limited(repo, &args, LOOK).is_some_and(|run| run.0) {
            repo.caller.say(format!("These branches on origin could not be deleted; nothing needs them: {}", there.iter().map(|name| name.as_str()).collect::<Vec<_>>().join(" ")));
        }
    }
    let ids: Vec<i64> = over.iter().map(|task| task.id()).collect();
    repo.change(|book| {
        for &id in &ids {
            if let Some(task) = find_mut(book, id)?.as_object_mut() {
                task.shift_remove("away_branches");
            }
        }
        Ok(())
    })
}

fn said(value: &Value) -> std::result::Result<Value, ()> {
    value.as_str().filter(|text| text.len() <= 50_000).map(Value::from).ok_or(())
}

fn flag(value: &Value) -> std::result::Result<Value, ()> {
    value.as_bool().map(Value::from).ok_or(())
}

fn list(value: &Value, each: impl Fn(&Value) -> std::result::Result<Value, ()>) -> std::result::Result<Value, ()> {
    let all = value.as_array().filter(|all| all.len() <= 200).ok_or(())?;
    all.iter().map(each).collect::<std::result::Result<Vec<_>, _>>().map(Value::from)
}

/// The record as far as it has only what it may have, in the types that the list knows.
fn checked(record: &Value, pictures: &[(String, String)]) -> std::result::Result<Map<String, Value>, ()> {
    let picture = |value: &Value| {
        let name = value.as_str().and_then(|said| said.strip_prefix(PICTURE)).ok_or(())?;
        pictures.iter().find(|each| each.0 == name).map(|each| Value::from(each.1.as_str())).ok_or(())
    };
    let inside = |text: &Value| {
        let mut text = said(text)?.as_str().unwrap_or_default().to_string();
        for (name, path) in pictures.iter().rev() {
            text = text.replace(&format!("{PICTURE}{name}"), path);
        }
        Ok::<_, ()>(Value::from(text))
    };
    let mut found = Map::new();
    for (key, value) in record.as_object().ok_or(())? {
        let value = match key.as_str() {
            "finished" | "message" | "said" | "failed" | "proof" => inside(value)?,
            "question" => inside(value)?,
            "only" => Value::from(value.as_str().filter(|only| only.is_empty() || ONLY.iter().any(|each| each.0 == *only)).ok_or(())?),
            "proven" | "shaky" => flag(value)?,
            "left" | "changed_proof" => list(value, said)?,
            "report" => list(value, |pair| match pair.as_array().map(Vec::as_slice) {
                Some([name, file]) => Ok(json!([inside(name)?, picture(file)?])),
                _ => Err(()),
            })?,
            "after" => {
                let after = value.as_object().ok_or(())?;
                let mut kept = Map::new();
                for (key, value) in after {
                    let value = match key.as_str() {
                        "code" => Value::from(value.as_i64().ok_or(())?),
                        "text" | "unproven" => inside(value)?,
                        "pictures" => list(value, picture)?,
                        _ => continue,
                    };
                    kept.insert(key.clone(), value);
                }
                Value::Object(kept)
            }
            "saw" => Value::Object(value.as_object().ok_or(())?.clone()),
            _ => return Err(()),
        };
        found.insert(key.clone(), value);
    }
    Ok(found)
}

/// The pictures of a record, written here: their name in it and where each lies now.
fn pictures(repo: &Repo, made: &str, record: &Value, key: &str, branch: &str) -> Result<Vec<(String, String)>> {
    let folder = repo.home.join("pictures");
    let mut found = Vec::new();
    for (at, name) in record.strs("pictures").into_iter().enumerate().take(50) {
        let end = Path::new(name).extension().map_or_else(String::new, |end| end.to_string_lossy().to_ascii_lowercase());
        let plain = !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
        if !plain || !["png", "jpg", "jpeg", "gif", "webp", "svg", "mp4", "webm", "mov"].contains(&end.as_str()) {
            continue;
        }
        let sealed = shown(repo, &format!("{made}:{FOLDER}/{}", at + 1))?.filter(|data| data.len() as u64 <= LARGEST + 100);
        let Some(data) = sealed.and_then(|data| unseal(key, branch, &format!("picture {}", at + 1), &data)) else { continue };
        fs::create_dir_all(&folder)?;
        let file = folder.join(format!("{}-away-{}-{name}", record.int("id"), &made[..8]));
        fs::write(&file, data)?;
        found.push((name.to_string(), path_text(&file)));
    }
    Ok(found)
}

/// Take in what the other machine handed back, as if the worker had done it here.
fn apply(repo: &Repo, task: &Value, back: &str, made: &str) -> std::result::Result<(), String> {
    let text = |error: crate::Error| match error {
        crate::Error::Stop(why) => why,
        _ => "it cannot be read".into(),
    };
    let id = task.id();
    let cwd = base(repo);
    let from = &task["away"];
    let sealed = shown(repo, &format!("{made}:{FOLDER}/record")).map_err(text)?.ok_or("it holds no record")?;
    let open = unseal(from.str("key"), back, "record", &sealed).ok_or("its record does not open with the key of this sending")?;
    let record = serde_json::from_slice::<Value>(&open).map_err(|_| "it holds no record")?;
    let known = ["id", "base", "work", "state", "task", "model", "effort", "pictures"];
    if record.as_object().is_none_or(|record| record.keys().any(|key| !known.contains(&key.as_str()))) || record.text("id") != id.to_string() || record.str("base") != from.str("base") {
        return Err("it is not the record of this task".into());
    }
    let state = record.str("state");
    if !["judging", "queued", "accepted", "asking", "open"].contains(&state) {
        return Err(format!("it names the state {}", short(state, 40)));
    }
    let tip = git(repo.caller, &["rev-parse", "--verify", &format!("{made}^1")], &cwd).map_err(text)?;
    if tip != record.str("work") || !super::ancestor(repo, from.str("base"), &tip).map_err(text)? {
        return Err("its work does not go on from what was sent".into());
    }
    let pictures = pictures(repo, made, &record, from.str("key"), back).map_err(text)?;
    let fields = checked(&record["task"], &pictures).map_err(|()| "it says more than a record may, or in a wrong form")?;
    let main = git(repo.caller, &["rev-parse", &repo.main], &cwd).map_err(text)?;
    let changed = git(repo.caller, &["diff", "--name-only", &format!("{main}...{tip}")], &cwd).map_err(text)?;
    let files: Vec<String> = changed.lines().map(String::from).collect();
    let branch = format!("agent-work/{id}");
    if let Some(had) = head(repo, &format!("refs/heads/{branch}")).map_err(text)? {
        if had != tip && !super::ancestor(repo, &had, &tip).map_err(text)? {
            let free = crate::copies::unused(repo.caller, &format!("{branch}-try"), &cwd).map_err(text)?;
            git(repo.caller, &["branch", &free, &had], &cwd).map_err(text)?;
        }
    }
    git(repo.caller, &["update-ref", &format!("refs/heads/{branch}"), &tip], &cwd).map_err(text)?;
    let rules: Vec<String> = crate::checks::checking_files(repo, &files).map_err(text)?.into_iter().collect();
    let (model, effort) = (record.str("model").to_string(), record.str("effort").to_string());
    repo.change(|book| {
        let mut own = find(book, id)?.clone();
        if !is_away(&own) || own["away"].str("branch") != from.str("branch") {
            return Ok(()); // Freed or dropped meanwhile: what came is ignored.
        }
        forget(&mut own);
        own["seen"] = now().into();
        if let Some(last) = own.list_mut("tries").last_mut() {
            last["model"] = model.clone().into();
            last["effort"] = effort.clone().into();
        }
        for (key, value) in &fields {
            if key != "failed" {
                own[key.as_str()] = value.clone();
            }
        }
        let message = fields.get("finished").and_then(Value::as_str).unwrap_or("").to_string();
        match state {
            "open" => {
                let why = fields.get("failed").and_then(Value::as_str).unwrap_or("").to_string();
                own["state"] = "open".into();
                own["finished"] = "".into();
                crate::claim::set_last_try(&mut own, "failed", why.clone().into());
                crate::claim::keep(book, &own)?;
                if crate::give_back::tool_missing(&why) {
                    crate::give_back::tool_first(book, id, &why)?;
                } else {
                    event(book, "stuck", json!({"task": id}));
                }
                return Ok(());
            }
            "asking" => {
                own["state"] = "asking".into();
                own["finished"] = "".into();
                own["put"] = 0.into();
            }
            _ => {
                // An answer has no work to build, so the judge reads it, where its kind has one.
                let answered = files.is_empty() && state == "accepted" && crate::workflows::flow(&own).look == "none";
                let next = if files.is_empty() { if answered { "accepted" } else { "judging" } } else if state == "judging" { "judging" } else { "queued" };
                // Measured here, on the lead's machine, before the judge sees it.
                let measure = next == "judging" && !files.is_empty() && crate::measure::due(&own);
                own["measure_due"] = measure.into();
                own["state"] = if measure { "queued" } else { next }.into();
                own["sent_back"] = "".into();
                own["queued"] = now().into();
                own["files"] = json!([]);
                own["blobs"] = json!({});
                own["check_changed"] = rules.clone().into();
                own["see"] = if next == "judging" && !files.is_empty() { format!("git diff {}...{branch}", repo.main).into() } else { "".into() };
                own["empty"] = files.is_empty().into();
                if files.is_empty() {
                    own["landed"] = json!([]);
                    own["finished"] = "".into();
                    own["message"] = message.clone().into();
                }
                event(book, "handed", json!({"task": id}));
            }
        }
        crate::claim::keep(book, &own)?;
        crate::results::page(repo, book)?;
        Ok(())
    })
    .map_err(text)
}

/// One line for each task that has been away very long, said once.
pub fn late(book: &mut Value) -> Vec<String> {
    let mut lines = Vec::new();
    let Some(tasks) = book.get_mut("tasks").and_then(Value::as_array_mut) else { return lines };
    for task in tasks {
        if is_away(task) && now() - task["away"].num("at") > LONG && !task["away"].is("warned") {
            lines.push(format!("Task {} has been away 3 hours with nothing back: look at {} once.", task.id(), place(task)));
            task["away"]["warned"] = true.into();
        }
    }
    lines
}
