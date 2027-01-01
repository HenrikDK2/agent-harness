//! Moving main, and what is recorded once it has moved.

use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Output;
use crate::checks::{checking_files, main_is_checked};
use crate::copies::{
    git_given, git_ok, git_said, ignored, put_back, release, unfinished, unused,
};
use crate::repo::{
    decode, dirty, event, find, find_mut, git, git_file, git_fine, moved_on, names, now, path as named, repairing, short, text, Fields, Repo,
};
use crate::results::page;
use crate::workflows::flow;
use crate::{stop, Caller, Result};
use super::*;

/// Put one commit on main. False when main moved meanwhile.
#[allow(clippy::too_many_arguments)]
pub(super) fn move_main(repo: &Repo, task: &Value, path: &Path, message: &str, base: &str, files: &[String], live: &Map<String, Value>, mixed: &[String]) -> Result<bool> {
    let caller = repo.caller;
    let changes = !files.is_empty() || !live.is_empty();
    if changes && git(caller, &["rev-parse", &repo.main], path)? != base {
        return Ok(false);
    }
    repo.change(|book| {
        let current = find(book, task.id())?;
        if task.is("group") && (current["group"] != task["group"] || current["group_left"] != task["group_left"]) {
            return stop(format!("Group {} changed during the check. Read the updated group, then hand in again.", task.id()));
        }
        if !["running", "building"].contains(&current.str("state")) || current.list("tries").len() != task.list("tries").len() {
            return stop(format!("Task {} is {} now, so nothing was put on {}. Report that and stop.", task.id(), current.str("state"), repo.main));
        }
        Ok(())
    })?;
    let new = heard(repo, task)?;
    if !new.is_empty() {
        return stop(new);
    }
    if !changes {
        return Ok(true);
    }
    let live_names: Vec<String> = live.keys().cloned().collect();
    look_again(repo, task, !live.is_empty())?;
    let same = wait_for_people(repo, task, message, &live_names, files, true)?;
    let mut ready = live_names.clone();
    ready.extend(same.into_iter().filter(|name| !live.contains_key(name)));
    let mut early = Vec::new();
    for (name, entry) in live {
        if *entry == json!(saved(caller, path, name)?) {
            early.push(name.as_str());
        }
    }
    let mut message = message.to_string();
    if !early.is_empty() {
        message += &format!(" ({}: already committed by the user or another task)", early.join(", "));
    }
    let parent = with_earlier(repo, task, path, base, as_before(task, mixed))?;
    let written = tree(caller, path, "HEAD", live)?;
    let commit = git(caller, &["commit-tree", &written, "-p", &parent, "-m", &format!("{message}\n\nTask: {}", task.id())], path)?;
    let moved = forward(repo, path, &commit, base, &ready)?;
    if !moved.status.success() {
        let checkout = repo.checkout();
        let Some(checkout) = checkout.filter(|_| git(caller, &["rev-parse", &repo.main], path).is_ok_and(|now| now == base)) else {
            return Ok(false);
        };
        let why: String = decode(&moved.stderr).trim().chars().take(500).collect();
        repo.change(|book| {
            let said = find(book, task.id())?.str("said").to_string();
            let question = format!("The work is finished, but git refuses to put it on {} in {}: {why} Can you clear that up?", repo.main, text(&checkout));
            put_back(repo, book, task, "asking", None, json!({"only": "files", "put": 0, "finished": said, "question": question}))
        })?;
        return stop(format!("Git refuses to update {}. The user is asked. Your work is kept. Report and stop.", repo.main));
    }
    if let Some(checkout) = repo.checkout() {
        // Else the user's next commit takes a submodule back.
        for name in files {
            if checkout.join(named(name)).join(".git").exists() && !git_ok(caller, &["submodule", "update", "-q", "--recursive", "--", name], &checkout)? {
                caller.say(format!("The submodule {name} in {} is still the old one. Tell the user to run: git submodule update", text(&checkout)));
            }
        }
    }
    Ok(true)
}

/// Others' unsaved edits in the same lines as the task's, as a commit of their own on `base`: `base` itself if there are none.
pub fn with_earlier(repo: &Repo, task: &Value, path: &Path, base: &str, mut before: Map<String, Value>) -> Result<String> {
    let caller = repo.caller;
    before.extend(task.get("kept_both").and_then(Value::as_object).cloned().unwrap_or_default());
    let since = format!("--since=@{}", first_start(task) as i64 + 1);
    let not: Option<String> = task.list("landed").last().and_then(Value::as_str).map(|commit| format!("^{commit}"));
    let mut own = Map::new();
    for (name, old) in before {
        let mut log = vec!["log", "-1", "--format=%h", &since, base];
        log.extend(not.as_deref());
        log.extend(["--", &name]);
        if git(caller, &log, path)?.is_empty() {
            // Or people saved it since.
            own.insert(name, old);
        }
    }
    if own.is_empty() {
        return Ok(base.to_string());
    }
    let written = tree(caller, path, base, &own)?;
    git(caller, &["commit-tree", &written, "-p", base, "-m", &format!("Unsaved edits from before task {}", task.id())], path)
}

/// Move main to this commit. `ready` are the files that already are in the main checkout as this makes them.
pub fn forward(repo: &Repo, path: &Path, commit: &str, base: &str, ready: &[String]) -> Result<Output> {
    let caller = repo.caller;
    let reference = format!("refs/heads/{}", repo.main);
    let update = |folder: &Path| git_fine(caller, &["update-ref", &reference, commit, base], folder);
    let Some(checkout) = repo.checkout() else { return update(&repo.home) };
    let mut changes = Map::new();
    for name in ready {
        let line = git(caller, &["ls-tree", commit, "--", name], path)?;
        let mut words = line.split_whitespace();
        let entry = match (words.next(), words.nth(1)) {
            // A folder where a file was: the file is gone.
            (Some(mode), Some(object)) if mode != "040000" => json!([mode, object]),
            _ => json!(["", ""]),
        };
        changes.insert(name.clone(), entry);
    }
    stage(caller, &checkout, &changes, &[])?; // Git then sees that the live files already are what main becomes.
    let written = git_said(caller, &["write-tree"], &checkout)?;
    if written == git(caller, &["rev-parse", &format!("{commit}^{{tree}}")], path)? {
        // No file is left to change.
        let moved = update(&checkout)?;
        if moved.status.success() {
            return Ok(moved);
        }
    }
    let moved = git_fine(caller, &["merge", "-q", "--ff-only", "--no-autostash", "--no-overwrite-ignore", commit], &checkout)?;
    if !moved.status.success() && !ready.is_empty() {
        let mut args = vec!["reset", "-q", "--"];
        args.extend(ready.iter().map(String::as_str));
        git_fine(caller, &args, &checkout)?;
    }
    Ok(moved)
}

pub(crate) fn tree(caller: &Caller, path: &Path, start: &str, changes: &Map<String, Value>) -> Result<String> {
    let file = text(&git_file(caller, path, "agent-index")?);
    let index = [("GIT_INDEX_FILE", file.as_str())];
    git_given(caller, &["read-tree", start], path, &index, None)?;
    stage(caller, path, changes, &index)?;
    git_given(caller, &["write-tree"], path, &index, None)
}

fn stage(caller: &Caller, folder: &Path, changes: &Map<String, Value>, index: &[(&str, &str)]) -> Result<()> {
    for (name, entry) in changes {
        let (mode, blob) = (entry[0].as_str().unwrap_or(""), entry[1].as_str().unwrap_or(""));
        let info = format!("{mode},{blob},{name}");
        let args: &[&str] = if blob.is_empty() { &["update-index", "--force-remove", "--", name] } else { &["update-index", "--add", "--replace", "--cacheinfo", &info] };
        git_given(caller, args, folder, index, None)?;
    }
    Ok(())
}

/// The commits of this task on main, oldest first.
pub fn landed(repo: &Repo, task: &Value, since: Option<f64>) -> Result<Vec<String>> {
    let since = format!("--since=@{}", since.unwrap_or_else(|| task.num("added")) as i64);
    let grep = format!("--grep=^Task: {}$", task.id());
    let found = git(repo.caller, &["log", "--reverse", "--format=%h", &grep, &since, &repo.main], &repo.home)?;
    Ok(found.split_whitespace().map(String::from).collect())
}

pub(super) fn landed_files(repo: &Repo, commits: &[String]) -> Result<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    for commit in commits {
        found.extend(names(repo.caller, &["show", "--format=", "--name-only", commit], &repo.home)?);
    }
    Ok(found)
}

/// The work is on main. The judge is next.
pub fn finish(repo: &Repo, was: &Value, path: &Path, message: &str, shown: &Value, left: Option<&[String]>, head: &str) -> Result<()> {
    let caller = repo.caller;
    let key = was.id();
    let done = repo.change(|book| {
        // Corrected in the moment when it landed. That is still to do.
        if moved_on(book, was)? && find(book, key)?.str("state") != "dropped" {
            let commits = landed(repo, was, None)?;
            find_mut(book, key)?["landed"] = commits.into();
            return Ok(None);
        }
        let mut task = find(book, key)?.clone();
        let dropped = task.str("state") == "dropped"; // In the moment when it landed.
        let commits = landed(repo, &task, None)?;
        let files = landed_files(repo, &commits)?;
        task["kept"] = "".into();
        let kept_apart = repo.home.join("left-out").join(key.to_string());
        let made = task.strs("made");
        let mut left_out: BTreeSet<String> = made
            .iter()
            .copied()
            .chain(task.strs("rewrote"))
            .filter(|each| {
                // A submodule leaves a patch.
                path.join(named(each)).exists() && made.contains(each) || kept_apart.join(named(each)).exists() || kept_apart.join(named(&format!("{each}.patch"))).exists()
            })
            .map(String::from)
            .collect();
        left_out.retain(|name| !files.contains(name));
        let mut left_out: Vec<String> = left_out.into_iter().collect();
        if task.is("skipped") {
            let ignored = ignored(caller, path)?;
            left_out.extend(task.strs("skipped").into_iter().filter(|name| ignored.iter().any(|each| each == name)).map(String::from));
        }
        let head = if head.is_empty() { git(caller, &["rev-parse", "HEAD"], path)? } else { head.to_string() };
        release(repo, &mut task)?;
        let changed: Vec<String> = files.iter().cloned().collect();
        main_is_checked(repo, book, repairing(book, &task), &changed)?;
        let changes_checks: BTreeSet<String> = checking_files(repo, &changed)?.into_iter().collect();
        let seen = task.is("passed") || flow(&task).look == "none" && !commits.is_empty() && changes_checks.is_empty();
        task["state"] = if dropped { "dropped" } else if seen { "accepted" } else { "judging" }.into();
        task["see"] = "".into();
        task["left_out"] = left_out.iter().take(20).cloned().collect::<Vec<_>>().into();
        task["empty"] = landed(repo, &task, Some(last_start(&task)))?.is_empty().into();
        task["left"] = match left {
            Some(left) => left.iter().take(20).cloned().collect::<Vec<_>>().into(),
            None => task.list("left").to_vec().into(),
        };
        task["files"] = json!([]);
        task["blobs"] = json!({});
        task["rewrote"] = json!([]);
        task["after"] = shown.clone();
        task["message"] = message.into();
        task["seen"] = now().into();
        task["landed"] = commits.clone().into();
        if !commits.is_empty() {
            event(book, "merged", json!({"task": key}));
        }
        task["made"] = json!([]);
        task["told_made"] = json!([]);
        task["finished"] = "".into();
        task["check_changed"] = changes_checks.into_iter().collect::<Vec<_>>().into();
        if seen && !dropped {
            task["told"] = false.into();
            task["issues"] = json!([]);
            task["still"] = json!([]);
        }
        if seen || dropped {
            task["waved"] = json!({});
        }
        if let Some(fields) = task.as_object_mut() {
            for name in ["live", "handed", "claimed", "kept_both", "beside", "ignored", "skipped", "stashes"] {
                fields.shift_remove(name);
            }
        }
        let unchecked = task.str("unchecked").to_string();
        let goes_on = seen && !dropped && crate::parts::landed(&mut task);
        if goes_on {
            task["closed"] = Value::Null;
        } else if seen && !dropped {
            crate::repo::closed(&mut task);
            crate::parts::file_enough(book, &mut task);
        }
        if !dropped && task.is("group") {
            crate::group::hand_in::landed(book, &task, &commits)?;
        }
        *find_mut(book, key)? = task;
        crate::group::remove(book, key)?;
        if goes_on {
            crate::repo::first_in_line(book, key);
        }
        page(repo, book)?;
        Ok(Some((dropped, seen, goes_on, commits, left_out, head, unchecked)))
    })?;
    let Some((dropped, seen, goes_on, commits, left_out, head, unchecked)) = done else { return Ok(()) };
    let branch = format!("agent-work/{key}");
    let tip = git_said(caller, &["rev-parse", "-q", "--verify", &format!("refs/heads/{branch}")], &repo.home)?;
    if tip == head {
        git_fine(caller, &["branch", "-D", &branch], &repo.home)?;
    } else if !tip.is_empty() {
        let late = unused(caller, &format!("{branch}-late"), &repo.home)?;
        git_fine(caller, &["branch", "-m", &branch, &late], &repo.home)?;
        let files = names(caller, &["diff", "--name-only", &head, &tip], &repo.home)?;
        caller.say(format!("NOT on {}: files that changed while `done` was running. They are on branch {late}: {}", repo.main, short(&files.join(", "), 300)));
    }
    let landed_as = if commits.is_empty() { "no files changed".to_string() } else { commits.join(" ") };
    let then = if dropped {
        let undo: Vec<&str> = commits.iter().rev().map(String::as_str).collect();
        format!("But the user dropped it at that moment. Say so in your report. Unwanted there too? agent task add \"Undo {}\" --as rework", undo.join(" "))
    } else if goes_on {
        "This part is done; the task goes on with what is left.".into()
    } else if seen {
        "It is done.".into()
    } else {
        "The judge looks at it later.".into()
    };
    caller.say(format!("Task {key} is on {}: {landed_as}. {then}", repo.main));
    if !left_out.is_empty() {
        caller.say(format!(
            "Not on {}, as git ignores them, or as they were written while the check or proof ran: {}. The last kind is in {}",
            repo.main,
            short(&left_out.join(", "), 300),
            repo.home.join("left-out").join(key.to_string()).display()
        ));
    }
    if !unchecked.is_empty() {
        caller.say(unchecked);
    }
    Ok(())
}

// ---------------------------------------------------------------- waiting for people

/// What in the main checkout must be saved or finished first: file names, and what git is still busy with.
pub fn in_the_way(repo: &Repo, files: &[String]) -> Result<(Vec<String>, String)> {
    let caller = repo.caller;
    let Some(checkout) = repo.checkout() else { return Ok((Vec::new(), String::new())) };
    let unsaved: BTreeSet<String> = dirty(caller, &checkout, &[])?.into_iter().collect();
    let mut tracked: BTreeSet<String> = if files.is_empty() { BTreeSet::new() } else { names(caller, &["ls-files"], &checkout)?.into_iter().collect() };
    let operation = unfinished(caller, &checkout)?;
    let mut busy = if operation.is_empty() { String::new() } else { format!("a {operation} is half done") };
    if busy.is_empty() {
        let lock = git_file(caller, &checkout, "index.lock")?;
        if lock.exists() {
            busy = format!("git is busy there, or was cut off and left {}", text(&lock));
        }
    }
    if !tracked.is_empty() && git_said(caller, &["config", "core.ignorecase"], &checkout)? == "true" {
        let lower: BTreeSet<String> = tracked.iter().map(|each| each.to_lowercase()).collect();
        tracked.extend(files.iter().filter(|name| lower.contains(&name.to_lowercase())).cloned());
    }
    // A link becomes a folder.
    let replaced = |name: &str| named(name).ancestors().skip(1).any(|each| tracked.contains(&text(each)) && checkout.join(each).is_symlink());
    let mut waits = Vec::new();
    for name in files {
        if unsaved.contains(name) || !tracked.contains(name) && !replaced(name) && in_use(caller, &checkout, name)? {
            waits.push(name.clone());
        }
    }
    Ok((waits, busy))
}

/// Whether something git does not know is where a new file must go.
fn in_use(caller: &Caller, folder: &Path, name: &str) -> Result<bool> {
    let file = folder.join(named(name));
    if file.is_dir() && !file.is_symlink() {
        return Ok(!names(caller, &["ls-files", "--others", "--", name], folder)?.is_empty());
    }
    Ok(fs::symlink_metadata(file).is_ok())
}
