//! `agent task wrap-up`: all that the project holds goes to origin, is proven there, and only then is removed here.
//! The skill `wrap-up` has the order and the judgement. Here is what must be exact.
//!
//!   items   everything here that could hold work, the one look at each folder, and what of it origin has
//!   files   secrets, sizes, the trees that go up, the given files
//!   refuse  what cannot be saved safely
//!   save    main and the `unfinished/` branches
//!   clean   remove what origin has; all the rest in one question
//!   proof   a fresh clone, and the report
//!   take    a clone takes the saved list over; a finished task's branch goes

use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use super::repo::{decode, git, git_fine, git_with, now, text, words_from, Fields, Repo};
use super::workflows::kind;
use super::{stop, Args, Result};

#[path = "wrap/away.rs"]
pub mod away;
#[path = "wrap/clean.rs"]
mod clean;
#[path = "wrap/files.rs"]
mod files;
#[path = "wrap/items.rs"]
mod items;
#[path = "wrap/proof.rs"]
mod proof;
#[path = "wrap/refuse.rs"]
mod refuse;
#[path = "wrap/save.rs"]
mod save;
#[path = "wrap/take.rs"]
mod take;

pub use save::PUSH;
pub use take::{pick_up, resume_from, tidy_later};

/// The branch without history that holds what a clone lacks.
const LIST: &str = "unfinished/list";
/// In the home folder, not the project's: what the user said about each origin, so no later run asks again, also in a
/// new clone.
const ORIGINS: &str = ".local/state/agent-harness/origins.json";
/// Refs that are no branches or tags, more than this in one namespace, are a tool's bookkeeping: no branch for each.
const MANY: usize = 50;
/// What the hosts refuse.
const BIG: u64 = 100_000_000;

/// Whose origin is, and who sees it.
pub struct Origin {
    pub url: String,
    /// None: nothing here can tell.
    pub mine: Option<bool>,
    pub private: bool,
}

/// Where git runs for what is about no worktree.
fn base(repo: &Repo) -> PathBuf {
    repo.checkout().unwrap_or_else(|| repo.here.clone())
}

/// git that talks to a server: it never waits for a password.
fn talk_in(repo: &Repo, args: &[&str], cwd: &Path) -> Result<std::process::Output> {
    git_with(repo.caller, args, cwd, &[("GIT_TERMINAL_PROMPT", "0")], None)
}

fn talk(repo: &Repo, args: &[&str]) -> Result<std::process::Output> {
    talk_in(repo, args, &base(repo))
}

/// Where git pushes to, when its own rewriting makes that another address than the one it fetches from: what is pushed
/// is looked for there.
fn rewritten(repo: &Repo) -> Result<Option<String>> {
    let resolved = |push: &[&str]| git_fine(repo.caller, &[&["remote", "get-url"][..], push, &["origin"]].concat(), &base(repo));
    let (from, to) = (resolved(&[])?, resolved(&["--push"])?);
    Ok((to.status.success() && to.stdout != from.stdout).then(|| decode(&to.stdout).trim().to_string()))
}

/// Origin, as git is to be asked for it.
fn place(repo: &Repo) -> Result<String> {
    Ok(rewritten(repo)?.unwrap_or_else(|| "origin".into()))
}

fn address(repo: &Repo) -> Result<Option<String>> {
    if let Some(other) = rewritten(repo)? {
        return Ok(Some(other));
    }
    for key in ["remote.origin.pushurl", "remote.origin.url"] {
        let found = git_fine(repo.caller, &["config", "--get", key], &base(repo))?;
        if found.status.success() {
            return Ok(Some(decode(&found.stdout).trim().to_string()));
        }
    }
    Ok(None)
}

/// A folder of this computer, as a path.
fn folder(repo: &Repo, url: &str) -> Option<PathBuf> {
    // `file://HOST/path`: git takes no other host than this computer.
    let path = url.strip_prefix("file://").map_or(url, |rest| &rest[rest.find('/').unwrap_or(0)..]);
    (path.starts_with('/') || path.starts_with('.') || !url.contains(':')).then(|| base(repo).join(path))
}

fn on_github(url: &str) -> Option<String> {
    let starts = ["https://github.com/", "http://github.com/", "git@github.com:", "ssh://git@github.com/"];
    let name = starts.iter().find_map(|start| url.strip_prefix(start))?;
    Some(name.trim_end_matches('/').trim_end_matches(".git").to_string())
}

fn answers(repo: &Repo) -> Value {
    fs::read(repo.caller.home().join(ORIGINS)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_else(|| json!({}))
}

/// The address at which anybody would read it over the web, when there is one.
fn web_address(url: &str) -> Option<String> {
    if let Some((scheme, rest)) = url.split_once("://") {
        let (host, path) = rest.split_once('/')?;
        let host = host.rsplit('@').next()?;
        return match scheme {
            "http" | "https" => Some(format!("{scheme}://{host}/{path}")),
            "ssh" => Some(format!("https://{}/{path}", host.split(':').next()?)),
            _ => None,
        };
    }
    let (host, path) = url.split_once(':')?;
    (!host.contains('/')).then(|| format!("https://{}/{path}", host.rsplit('@').next().unwrap_or(host)))
}

/// Private only when this is proven: nobody reads it without signing in, and we do. A network fault proves nothing.
fn private(repo: &Repo, url: &str) -> Result<bool> {
    let Some(web) = web_address(url) else { return Ok(false) };
    let mut anonymous = repo.caller.command("git");
    for (name, _) in &repo.caller.env {
        if name.as_encoded_bytes().starts_with(b"GIT_") {
            anonymous.env_remove(name);
        }
    }
    // No settings of anybody: they may hold a password, or send the address over ssh.
    let nothing = [("HOME", "/nonexistent"), ("XDG_CONFIG_HOME", "/nonexistent"), ("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_TERMINAL_PROMPT", "0"), ("GIT_ASKPASS", ""), ("SSH_ASKPASS", "")];
    let limit = ["-c", "credential.helper=", "-c", "http.lowSpeedLimit=1", "-c", "http.lowSpeedTime=20"];
    let answer = anonymous.envs(nothing).args(limit).args(["ls-remote", &web, "HEAD"]).current_dir("/").output()?;
    if answer.status.success() {
        return Ok(false);
    }
    let said = decode(&answer.stderr);
    let refused = ["could not read Username", "Authentication failed", "terminal prompts disabled", "error: 401", "error: 403", "error: 404", "not found"];
    Ok(refused.iter().any(|sign| said.contains(sign)) && talk(repo, &["ls-remote", "--heads", "origin"])?.status.success())
}

/// Whose it is. Who sees it is asked only for a wrap-up.
fn owner(repo: &Repo) -> Result<Origin> {
    let Some(url) = address(repo)? else {
        return stop("Refused: this project has no origin, so nothing can be saved anywhere. Ask the user for one, then: git remote add origin ADDRESS");
    };
    let mut found = Origin { url, mine: None, private: false };
    let said = &answers(repo)[found.url.as_str()];
    if said.is_object() {
        found.mine = Some(said.is("mine"));
    } else if let Some(path) = folder(repo, &found.url) {
        found.mine = Some(fs::metadata(path).is_ok_and(|it| it.uid() == unsafe { libc::getuid() }));
    } else if let Some(name) = on_github(&found.url) {
        let answer = repo.caller.command("gh").args(["repo", "view", &name, "--json", "viewerPermission"]).current_dir(base(repo)).output();
        // The name in the address alone says nothing.
        found.mine = answer.ok().filter(|answer| answer.status.success()).and_then(|answer| serde_json::from_slice::<Value>(&answer.stdout).ok()).map(|answer| answer.str("viewerPermission") == "ADMIN");
    }
    Ok(found)
}

fn origin(repo: &Repo) -> Result<Origin> {
    let mut found = owner(repo)?;
    found.private = match folder(repo, &found.url) {
        Some(_) => found.mine == Some(true),
        None => private(repo, &found.url)?,
    };
    Ok(found)
}

const ASK: &str = "Nothing here can tell whose it is (only a signed-in `gh` could, and only for GitHub). Ask the user once: is it theirs? Then: agent task wrap-up --mine \"THEIR WORDS\", or --theirs \"THEIR WORDS\" (nothing is pushed). The answer is kept for this origin";

/// The user's answer about this origin, kept for it.
fn note_answer(repo: &Repo, args: &Args) -> Result<()> {
    let said = [(&args.mine, true), (&args.theirs, false)];
    let Some((words, mine)) = said.into_iter().find_map(|(words, mine)| Some((words.as_deref()?, mine))) else { return Ok(()) };
    let Some(url) = address(repo)? else { return Ok(()) };
    let mut all = answers(repo);
    all[url.as_str()] = json!({"mine": mine, "words": words_from(repo.caller, words)?});
    let file = repo.caller.home().join(ORIGINS);
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(file, all.to_string())?;
    Ok(())
}

/// Origin, but only one that may be pushed to.
fn ours(repo: &Repo) -> Result<Origin> {
    let found = origin(repo)?;
    match found.mine {
        Some(true) => Ok(found),
        Some(false) => stop(format!("Refused: {} is not the user's, so nothing is pushed there. Tell the user.", found.url)),
        None => stop(format!("Not done: {}\n{ASK}", found.url)),
    }
}

/// Refused while anything works: what it has not written yet would look done with.
fn still(repo: &Repo, book: &Value) -> Result<()> {
    let running: Vec<String> = book.list("tasks").iter().filter(|task| task.str("state") == "running").map(|task| task.id().to_string()).collect();
    if !running.is_empty() || !repo.is_free("builder") {
        let what = if running.is_empty() { "the builder".into() } else { running.join(", ") };
        return stop(format!("Not yet: work is still going on ({what}). Let it end; a worker that is gone: agent task stuck ID \"WHY\" --ended"));
    }
    Ok(())
}

/// A task from before the wrap-up that nobody began is not begun now: only fixes are.
pub fn held(book: &Value, task: &Value) -> bool {
    book.is("wrapup") && task.str("state") == "open" && (task.id() as f64) < book["wrapup"].num("next") && kind(task) != "fix" && !task.is("fault")
}

/// The line of the lead's screen.
pub fn step(book: &Value) -> Option<String> {
    if !book.is("wrapup") {
        return None;
    }
    let held: Vec<String> = book.list("tasks").iter().filter(|task| held(book, task)).map(|task| task.id().to_string()).collect();
    let held = if held.is_empty() { String::new() } else { format!(" Not begun now: {} (a known fault among them? agent task as fix ID).", held.join(", ")) };
    Some(format!("Wrapping up for the user (skill wrap-up).{held} Where it stands: agent task wrap-up"))
}

/// The wrap-up that the user asked for, or a refusal.
fn asked(repo: &Repo) -> Result<Value> {
    let book = repo.read()?;
    if !book.is("wrapup") {
        return stop("Refused: only when the user asks for it: agent task wrap-up \"USER'S WORDS\"");
    }
    Ok(book)
}

fn begin(repo: &Repo, args: &Args) -> Result<()> {
    note_answer(repo, args)?;
    let words = args.words.first().map(|words| words_from(repo.caller, words)).transpose()?;
    let found = origin(repo)?;
    let book = repo.change(|book| {
        if let Some(words) = &words {
            if !book.is("wrapup") {
                book["wrapup"] = json!({"words": words, "at": now(), "next": book.num("next") as i64});
            }
        }
        Ok(book.clone())
    })?;
    if !book.is("wrapup") {
        return if args.mine.is_some() || args.theirs.is_some() {
            repo.caller.say("Noted for this origin. Now run: agent task");
            Ok(())
        } else {
            stop("Refused: only when the user asks for it: agent task wrap-up \"USER'S WORDS\"")
        };
    }
    let seen = if found.private { "private" } else { "not proven private, so it counts as public" };
    let whose: String = match found.mine {
        Some(true) => "the user's".into(),
        Some(false) => "NOT the user's: nothing is pushed there. Tell the user".into(),
        None => ASK.into(),
    };
    let mut said = vec![format!("Origin {} ({seen}): {whose}.", found.url)];
    let state = |wanted: &[&str]| book.list("tasks").iter().filter(|task| wanted.contains(&task.str("state"))).map(|task| task.id().to_string()).collect::<Vec<_>>().join(", ");
    let running = state(&["running"]);
    if !running.is_empty() {
        said.push(format!("Still running: {running}. Let them end; one whose worker is gone: agent task stuck ID \"WHY\" --ended"));
    }
    said.extend(step(&book));
    said.push("Then, in this order: faults fixed and release build, work landed, agent task wrap-up save [PATH...], wrap-up clean, wrap-up proof. To stop wrapping up: agent task resume".into());
    repo.caller.say(said.join("\n"));
    Ok(())
}

pub fn wrapup(repo: &Repo, args: &Args) -> Result<()> {
    if repo.worker_slot().is_some() {
        return stop("Only the lead wraps up.");
    }
    fs::create_dir_all(&repo.home)?;
    let rest = args.words.get(1..).unwrap_or_default();
    let one_at_a_time = || repo.lock("wrapup", "Another wrap-up works here now. Wait for it.", None);
    match args.words.first().map(String::as_str) {
        Some("save") => {
            let _held = one_at_a_time()?;
            note_answer(repo, args)?;
            save::save(repo, args, rest)
        }
        Some("clean") => {
            let _held = one_at_a_time()?;
            clean::clean(repo, args, rest)
        }
        Some("proof") => {
            let _held = one_at_a_time()?;
            proof::proof(repo)
        }
        Some("tidy") => take::tidy(repo),
        _ => begin(repo, args),
    }
}

/// `1.2 MB`, never `0.0 MB` for something.
fn size(bytes: u64) -> String {
    match bytes {
        0..100_000 => format!("{} KB", bytes.div_ceil(1000)),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

/// Where git keeps a commit's tree.
fn tree(repo: &Repo, commit: &str) -> Result<String> {
    git(repo.caller, &["rev-parse", &format!("{commit}^{{tree}}")], &base(repo))
}

fn sha(repo: &Repo, name: &str) -> Result<Option<String>> {
    let found = git_fine(repo.caller, &["rev-parse", "-q", "--verify", &format!("{name}^{{commit}}")], &base(repo))?;
    Ok(found.status.success().then(|| decode(&found.stdout).trim().to_string()))
}

fn ancestor(repo: &Repo, commit: &str, tip: &str) -> Result<bool> {
    Ok(git_fine(repo.caller, &["merge-base", "--is-ancestor", commit, tip], &base(repo))?.status.success())
}

fn path_text(path: &std::path::Path) -> String {
    text(path)
}
