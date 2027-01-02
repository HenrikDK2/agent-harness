//! Unsaved edits in the checkout that a task works on.

use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use crate::copies::{
    behind_link, git_given,
    with_live_files,
};
use crate::repo::{
    decode, dirty, find_mut, git, git_file, git_fine, git_in, git_with, path as named, quote, text, Fields, Repo,
    CONFIG,
};
use crate::{stop, Caller, Error, Result};
use super::*;

pub(crate) fn secret(name: &str) -> bool {
    let starts = [0].into_iter().chain(name.match_indices('/').map(|(at, _)| at + 1));
    let key = [".pem", ".p12", ".key"].iter().any(|end| name.ends_with(end));
    key || starts.map(|at| &name[at..]).any(|rest| {
        let env = rest == ".env" || rest.strip_prefix(".env.").is_some_and(|kind| !kind.starts_with("example") && !kind.starts_with("sample"));
        env || ["credentials.json", "id_rsa", "id_ed25519"].contains(&rest)
    })
}

// ---------------------------------------------------------------- files edited straight in the main checkout

/// {name: [mode, object]} of the files as they are now, stored in git. A deleted file has no object.
pub fn blobs(caller: &Caller, folder: &Path, files: &[String]) -> Result<Map<String, Value>> {
    let mut found = Map::new();
    for name in files {
        let file = folder.join(named(name));
        let entry = if behind_link(folder, name) {
            json!(["", ""])
        } else if file.is_symlink() {
            let to = fs::read_link(&file)?;
            json!(["120000", git_given(caller, &["hash-object", "-w", "--stdin"], folder, &[], Some(to.as_os_str().as_bytes()))?])
        } else if file.is_file() {
            let path = CString::new(file.as_os_str().as_bytes()).map_err(|why| Error::Fault(why.to_string()))?;
            let mode = if unsafe { libc::access(path.as_ptr(), libc::X_OK) } == 0 { "100755" } else { "100644" };
            json!([mode, git(caller, &["hash-object", "-w", "--", name], folder)?])
        } else {
            json!(["", ""])
        };
        found.insert(name.clone(), entry);
    }
    Ok(found)
}

fn direct_dirty(repo: &Repo, checkout: &Path) -> Result<Vec<String>> {
    let direct = repo.config().direct.clone();
    let folders: Vec<&str> = direct.iter().map(String::as_str).collect();
    dirty(repo.caller, checkout, &folders)
}

/// The unsaved edits that exist in the live folders before a task begins, so they are never taken for its work.
pub fn live_edits(repo: &Repo) -> Result<Map<String, Value>> {
    let Some(checkout) = repo.checkout() else { return Ok(Map::new()) };
    if repo.config().direct.is_empty() {
        return Ok(Map::new());
    }
    let mut files = direct_dirty(repo, &checkout)?;
    files.retain(|name| !checkout.join(named(name)).join(".git").exists());
    blobs(repo.caller, &checkout, &files)
}

/// The number this worker was given. After a second start it is 3.2, and then 3 alone is refused.
pub fn called(task: &Value) -> String {
    if task.is("called") {
        task.text("called")
    } else {
        task.text("id")
    }
}

/// `os.path.abspath`: without `.` and `..`, by the words alone.
fn normal(path: &Path) -> PathBuf {
    let mut found = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                found.pop();
            }
            other => found.push(other),
        }
    }
    found
}

/// `os.path.relpath`.
fn relative(path: &Path, base: &Path) -> String {
    let (path, base) = (normal(path), normal(base));
    let (path, base): (Vec<_>, Vec<_>) = (path.components().collect(), base.components().collect());
    let shared = path.iter().zip(&base).take_while(|(a, b)| a == b).count();
    let found: PathBuf = base[shared..].iter().map(|_| Component::ParentDir).chain(path[shared..].iter().copied()).collect();
    if found.as_os_str().is_empty() {
        ".".into()
    } else {
        text(&found)
    }
}

/// The last time this try began.
pub(super) fn last_start(task: &Value) -> f64 {
    task.list("tries").last().map_or(0.0, |last| last.num("at"))
}

pub(super) fn first_start(task: &Value) -> f64 {
    task.list("tries").first().map_or(0.0, |first| first.num("at"))
}

/// The files under the live folders that this task changed, from the names the worker gave, now or before it had to wait.
pub fn live_files(repo: &Repo, task: &mut Value, given: &[String], resumed: bool) -> Result<Vec<String>> {
    let caller = repo.caller;
    let Some(checkout) = repo.checkout() else {
        if given.is_empty() {
            return Ok(Vec::new());
        }
        return stop(format!(
            "{0} is not checked out anywhere now, and this task's live files belong there. The user must open it first: agent task ask {1} \"Please check out {0} again, with your unsaved files.\" --only files",
            repo.main,
            called(task)
        ));
    };
    let mut found: Vec<String> = Vec::new();
    let book = if given.is_empty() { json!({}) } else { repo.read()? };
    let claims: Vec<&Value> = book.list("tasks").iter().filter(|each| each.id() != task.id() && each.is("claimed") && !["accepted", "dropped"].contains(&each.str("state"))).collect();
    for spoken in given {
        let meant = if repo.here == checkout { caller.path(named(spoken)) } else { checkout.join(named(spoken)) };
        let name = relative(&meant, &checkout);
        let direct = repo.config().direct.clone();
        let inside_direct = direct.iter().any(|folder| {
            let folder = folder.trim_end_matches('/');
            name == folder || name.starts_with(&format!("{folder}/"))
        });
        let slot = repo.slot(task.text("slot"));
        if !inside_direct {
            if !checkout.join(named(&name)).exists() && !slot.join(named(&name)).exists() {
                return stop(format!("There is no file {name}. Is it part of the message? Put all of that in quotes: agent task done {} \"WHAT CHANGED\"", called(task)));
            }
            let folders = if direct.is_empty() { format!("nothing, as {CONFIG} lists no `direct` folders") } else { direct.join(", ") };
            return stop(format!("{name} belongs in your own copy, which `done` takes whole. Name only files under: {folders}"));
        }
        let spelled = named(&name);
        let inside = spelled.ancestors().find(|each| each.file_name().is_some() && checkout.join(each).join(".git").exists());
        if let Some(inside) = inside {
            return stop(format!(
                "{0} is a repository of its own, so `done` takes nothing from there. Undo your own edits there, and make them in your own copy instead, in {1}. Commit and push it there. Then run `done` without that name.",
                text(inside),
                text(&slot.join(inside))
            ));
        }
        let changed = dirty(caller, &checkout, &[&name])?;
        let file = checkout.join(&spelled);
        // Also a folder that is gone.
        if !changed.contains(&name) && (!changed.is_empty() || file.is_dir() && !file.is_symlink()) {
            let there: Vec<String> = changed.iter().take(60).map(|each| quote(each)).collect();
            return stop(format!("{name} is a folder, and others may work in it. Name each file you changed. Changed there now:\n  {}", there.join("\n  ")));
        }
        if changed.is_empty() {
            let literal = [("GIT_LITERAL_PATHSPECS", "0")];
            if file.is_file() && git_with(caller, &["check-ignore", "-q", "--", &name], &checkout, &literal, None)?.status.success() {
                return stop(format!(
                    "Git ignores {name}, so it will not land. Part of the work? {} add -f {}\nThen run the same `done` again. Not part of it? Leave that name out.",
                    git_in(&checkout),
                    quote(&name)
                ));
            }
            if landed_files(repo, &landed(repo, task, Some(last_start(task)))?)?.contains(&name) {
                continue; // An earlier `done` was cut off after landing.
            }
            let since = if task.is("finished") && task.is("waited") { task.num("waited") } else { first_start(task) };
            if !git(caller, &["log", "-1", "--format=%h", &format!("--since=@{}", since as i64), &repo.main, "--", &name], &checkout)?.is_empty() {
                task.list_mut("by_people").push(name.clone().into()); // Committed since the task began, by the user or with another task.
                continue;
            }
            let kept = task.get("blobs").and_then(|blobs| blobs.get(&name)).and_then(|kept| kept[1].as_str());
            let other = kept.map_or(String::new(), |object| format!(" Someone else did? The version of this task: git show {object}\nAsk if it is still wanted: agent task ask {} \"...\"", called(task)));
            return stop(format!("{name} has no changes in {}. Did you undo them yourself? Then leave that name out.{other}", text(&checkout)));
        }
        let one = std::slice::from_ref(&name);
        if resumed {
            if let Some(saved) = task.get("blobs").and_then(|blobs| blobs.get(&name)) {
                if blobs(caller, &checkout, one)?.get(&name) != Some(saved) {
                    return stop(format!(
                        "{name} was changed again while this work waited, maybe by someone who is not done. The version of this task: git show {}\nCompare. Was that you, or may all of it land? agent task done {1} \"WHAT CHANGED\" {2}\nNot sure? agent task ask {1} \"...\"",
                        saved[1].as_str().unwrap_or(""),
                        called(task),
                        quoted(given)
                    ));
                }
            }
        }
        if let Some(before) = task.get("live").and_then(|live| live.get(&name)) {
            if blobs(caller, &checkout, one)?.get(&name) == Some(before) {
                return stop(format!("{name} has not changed since this task began, so those edits are someone else's. All of them this task's? Only the manager gives them to it: agent task own"));
            }
        }
        if let Some(other) = claims.iter().find(|each| each["claimed"].get(&name).is_some()) {
            return stop(format!("{name} lands with task {}: the manager gave it that file. Leave the name out.", other.id()));
        }
        found.push(name);
    }
    let secrets: Vec<&str> = found.iter().map(String::as_str).filter(|name| secret(name)).collect();
    if !secrets.is_empty() {
        return stop(format!("These look like secrets: {}. Leave them out.", secrets.join(", ")));
    }
    let mut seen = BTreeSet::new();
    found.retain(|name| seen.insert(name.clone()));
    Ok(found)
}

/// Take what was already unsaved when the task began out of the live files in the copy, so that it stays unsaved.
/// Not where the task changed the same lines. Those files keep both.
pub(super) fn leave_out_earlier(repo: &Repo, task: &Value, path: &Path, live: &[String]) -> Result<Vec<String>> {
    let caller = repo.caller;
    let (mut mixed, mut own) = (Vec::new(), Map::new());
    for (name, now) in blobs(caller, path, live)? {
        let old = task.get("live").and_then(|live| live.get(&name)).unwrap_or(&now).clone();
        let main = json!(saved(caller, path, &name)?);
        if old == now || old == main {
            continue;
        }
        let (mode, object) = (|at: usize| now[at].as_str().unwrap_or(""), |of: &Value| of[1].as_str().unwrap_or("").to_string());
        let (new, before, there) = (object(&now), object(&old), object(&main));
        let link = [&now, &old, &main].iter().any(|each| each[0] == "120000");
        let merged = if !new.is_empty() && !before.is_empty() && !there.is_empty() && !link {
            Some(git_fine(caller, &["merge-file", "--object-id", &new, &before, &there], path)?)
        } else {
            None
        };
        match merged {
            Some(merged) if merged.status.success() => {
                own.insert(name, json!([mode(0), decode(&merged.stdout).trim()]));
            }
            _ => mixed.push(name),
        }
    }
    if !own.is_empty() {
        tree(caller, path, "HEAD", &own)?;
        let index = git_file(caller, path, "agent-index")?;
        let mut args = vec!["checkout-index", "-f", "--"];
        args.extend(own.keys().map(String::as_str));
        git_given(caller, &args, path, &[("GIT_INDEX_FILE", &text(&index))], None)?;
    }
    Ok(mixed)
}

/// Files in the live folders that changed during this task, but that the worker did not name.
pub fn unnamed(repo: &Repo, task: &Value, live: &[String]) -> Result<Vec<String>> {
    let before = task.get("live");
    let book = repo.read()?;
    let tasks = book.list("tasks").iter().filter(|each| each.str("state") != "dropped");
    let handed: Vec<&Value> = tasks.flat_map(|each| ["handed", "claimed"].into_iter().filter(|key| each.is(key) && (*key == "handed" || each.id() != task.id())).map(|key| &each[key])).collect();
    Ok(live_edits(repo)?
        .into_iter()
        .filter(|(name, blob)| !live.contains(name) && before.and_then(|before| before.get(name)) != Some(blob) && !handed.iter().any(|each| each.get(name) == Some(blob)))
        .map(|(name, _)| name)
        .collect())
}

/// Put the live files in the task's branch too, for the builder. They stay as they are in the main checkout. Where others'
/// unsaved edits are in the same lines, how the file was before is noted, for a commit of its own.
pub fn take_live(repo: &Repo, task: &Value, path: &Path, message: &str, live: &[String]) -> Result<()> {
    let caller = repo.caller;
    look_again(repo, task, !live.is_empty())?;
    let (mixed, taken) = with_live_files(repo, path, live, || Ok((leave_out_earlier(repo, task, path, live)?, blobs(caller, path, live)?)))?;
    let written = tree(caller, path, "HEAD", &taken)?;
    let commit = git(caller, &["commit-tree", &written, "-p", "HEAD", "-m", message], path)?;
    git(caller, &["reset", "-q", "--hard", &commit], path)?;
    repo.change(|book| {
        let own = find_mut(book, task.id())?;
        let mut handed = own.get("handed").and_then(Value::as_object).cloned().unwrap_or_default();
        let there = repo.checkout().map_or(Ok(Map::new()), |checkout| blobs(caller, &checkout, live))?;
        handed.extend(there);
        own["handed"] = handed.into();
        let mut first = as_before(task, &mixed);
        first.extend(own.get("kept_both").and_then(Value::as_object).cloned().unwrap_or_default());
        own["kept_both"] = first.into();
        Ok(())
    })
}

/// How these live files were when the task began, but those that were not there.
pub(super) fn as_before(task: &Value, names: &[String]) -> Map<String, Value> {
    let live = task.get("live").and_then(Value::as_object);
    let there = live.into_iter().flatten().filter(|(name, old)| names.contains(name) && !old[1].as_str().unwrap_or("").is_empty());
    there.map(|(name, old)| (name.clone(), old.clone())).collect()
}
