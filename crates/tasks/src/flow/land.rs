//! Bringing finished work to main: main comes in, the check looks at both together, and main moves in one commit.
//! The user's unsaved edits are never written over.

use serde_json::{json, Value};
use std::path::Path;

use super::book::{all_done_name, find, find_mut, items, left};
use super::{check, together, worker};
use crate::copies::{conflicts, git_ok, hand_over};
use crate::landing::{blobs, forward};
use crate::repo::{decode, dirty, event, git, git_file, git_fine, names, now, text, Fields, Repo};
use crate::{stop, Result};

pub(super) enum Landed {
    /// As this commit.
    Yes(String),
    /// Finished, but something of the user's is in the way.
    Held(String),
    /// Together with main it does not work.
    Broken(String),
}

fn live(task: &Value) -> Vec<String> {
    task.list("items").iter().flat_map(|item| item.strs("live")).map(String::from).collect()
}

/// Main comes into the copy. The files that both changed in the same places, left open in the copy, where there are some.
pub(super) fn bring_in_main(repo: &Repo, task: &Value, path: &Path) -> Result<Option<Vec<String>>> {
    let caller = repo.caller;
    if git_ok(caller, &["merge-base", "--is-ancestor", &repo.main, "HEAD"], path)? {
        return Ok(None);
    }
    let merged = git_fine(caller, &["merge", "-q", "--no-edit", &repo.main], path)?;
    if merged.status.success() {
        return Ok(None);
    }
    // A live file is in the main checkout as it is to be: all who edited it did so there.
    let live = live(task);
    if let Some(checkout) = repo.checkout() {
        for name in conflicts(caller, path)?.iter().filter(|name| live.contains(name)) {
            worker::put_live(repo, &checkout, path, name)?;
            git(caller, &["add", "-A", "--sparse", "--", name], path)?;
        }
    }
    let open = conflicts(caller, path)?;
    if !open.is_empty() {
        return Ok(Some(open));
    }
    if !git_file(caller, path, "MERGE_HEAD")?.exists() {
        return stop(format!("git could not bring in {}: {}", repo.main, decode(&merged.stderr).trim()));
    }
    git(caller, &["commit", "-q", "--no-verify", "--no-edit"], path)?;
    Ok(None)
}

/// All finished items go to main, and the bundle is over.
pub(super) fn finish(repo: &Repo, id: i64, path: &Path) -> Result<Landed> {
    let mut times = 3;
    let mut passed = Value::Null;
    let (_one, task) = loop {
        let one = repo.lock("land", "", Some(&json!({"id": id})))?;
        let mut task = find(&repo.read()?, id)?.clone();
        // Dropped or given back while this was checked: the copy may be another bundle's by now.
        if !matches!(task.str("state"), "running" | "review" | "ready") || !task["slot"].is_i64() || repo.slot(task.text("slot")) != path {
            return stop(format!("Bundle {id} is {} now, so nothing of it lands. Its work is on the branch {}.", task.str("state"), super::book::branch(id)));
        }
        if !passed.is_null() {
            task["checked"] = passed.clone();
        }
        if let Some(files) = bring_in_main(repo, &task, path)? {
            return Ok(Landed::Broken(worker::conflict(repo, id, &files)));
        }
        let (head, base) = (git(repo.caller, &["rev-parse", "HEAD"], path)?, git(repo.caller, &["rev-parse", &repo.main], path)?);
        // Checked already, or main moved in each of the checks: then it is held until this one is through.
        if task["checked"] == json!([head, base]) || together::stands(repo, &task, path, &base)? || times == 0 {
            break (one, task);
        }
        times -= 1;
        // Others land meanwhile, and are checked together with this one.
        drop(one);
        if let Some(why) = check::check(repo, &task, path, &base)? {
            return Ok(Landed::Broken(why));
        }
        passed = json!([head, base]);
    };
    let checked = together::as_checked(repo, &task, path)?;
    let landed = put_on_main(repo, &task, path)?;
    if let Landed::Yes(commit) = &landed {
        over(repo, id, path, commit, checked)?;
    }
    Ok(landed)
}

/// What the copy holds becomes the next commit of main. The copy has all of main. Only with the lock `land`.
pub(super) fn put_on_main(repo: &Repo, task: &Value, path: &Path) -> Result<Landed> {
    let caller = repo.caller;
    for _ in 0..3 {
        let base = git(caller, &["rev-parse", &repo.main], path)?;
        let head = git(caller, &["rev-parse", "HEAD"], path)?;
        if task["checked"] != json!([head, base]) && !together::stands(repo, task, path, &base)? {
            if let Some(why) = check::check(repo, task, path, &base)? {
                return Ok(Landed::Broken(why));
            }
        }
        let files = names(caller, &["diff", "--name-only", &base, "HEAD"], path)?;
        if files.is_empty() {
            return Ok(Landed::Yes(base));
        }
        let message = all_done_name(task);
        let commit = git(caller, &["commit-tree", "HEAD^{tree}", "-p", &base, "-m", &message], path)?;
        let ready = match in_the_way(repo, task, path, &files)? {
            Ok(ready) => ready,
            Err(why) => return Ok(Landed::Held(why)),
        };
        let lost = hand_over(repo, path)?;
        if !lost.is_empty() {
            return Ok(Landed::Held(format!("commits inside submodule {} are only in {}. Push them from there, then land again.", lost.join(", "), text(path))));
        }
        let moved = forward(repo, path, &commit, &base, &ready)?;
        if moved.status.success() {
            return Ok(Landed::Yes(commit));
        }
        if git(caller, &["rev-parse", &repo.main], path)? == base {
            return Ok(Landed::Held(format!("git refuses to change the main checkout: {}", decode(&moved.stderr).trim().chars().take(500).collect::<String>())));
        }
        // The user saved something meanwhile.
        if let Some(files) = bring_in_main(repo, task, path)? {
            return Ok(Landed::Broken(worker::conflict(repo, task.id(), &files)));
        }
    }
    Ok(Landed::Held(format!("{} moved again and again meanwhile.", repo.main)))
}

/// The files of the main checkout that are as this makes them already, or whose unsaved edits are in the way.
fn in_the_way(repo: &Repo, task: &Value, path: &Path, files: &[String]) -> Result<std::result::Result<Vec<String>, String>> {
    let Some(checkout) = repo.checkout() else { return Ok(Ok(Vec::new())) };
    let only: Vec<&str> = files.iter().map(String::as_str).collect();
    let (live, mut ready, mut other) = (live(task), Vec::new(), Vec::new());
    for name in dirty(repo.caller, &checkout, &only)? {
        if live.contains(&name) {
            ready.push(name); // Later edits in it stay as they are: unsaved, on top of this.
            continue;
        }
        let now = blobs(repo.caller, &checkout, std::slice::from_ref(&name))?;
        let is = now.get(&name).and_then(|entry| entry[1].as_str()).unwrap_or("").to_string();
        let wanted = git(repo.caller, &["rev-parse", "-q", "--verify", &format!("HEAD:{name}")], path).unwrap_or_default();
        if is == wanted { ready.push(name) } else { other.push(name) }
    }
    if other.is_empty() {
        return Ok(Ok(ready));
    }
    Ok(Err(format!("these files have unsaved edits in {}, which it would write over: {}.", text(&checkout), other.join(", "))))
}

/// The finished items are on main. With none left the bundle is over, and its copy is free.
pub(super) fn over(repo: &Repo, id: i64, path: &Path, commit: &str, checked: Option<String>) -> Result<()> {
    let gone = repo.change(|book| {
        event(book, "landed", json!({"task": id, "commit": commit, "head": checked}));
        let task = find_mut(book, id)?;
        for item in task.list_mut("items") {
            if item.str("state") == "done" {
                item["state"] = "landed".into();
                item["landed"] = commit.into();
            }
        }
        task["fault"] = "".into();
        if left(task) > 0 {
            return Ok(false);
        }
        task["state"] = "accepted".into();
        task["accepted"] = now().into();
        worker::release(repo, task)?;
        Ok(true)
    })?;
    if gone {
        // All of it is on main.
        git_fine(repo.caller, &["branch", "-q", "-D", &super::book::branch(id)], path)?;
    }
    Ok(())
}

pub(super) fn has_work(task: &Value) -> bool {
    items(task, "done").iter().any(|item| item.is("commits"))
}
