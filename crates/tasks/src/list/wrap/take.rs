//! A clone without a list takes the saved one over; a task starts from its branch; and when a task is done and in
//! origin's main, its branch goes.

use serde_json::{json, Value};
use std::fs::{self, File};
use std::path::Path;

use super::{ancestor, base, items, path_text, sha, talk, Args, LIST};
use crate::repo::{decode, git, git_with, os, short, Fields, Repo};
use crate::{stop, Result};

fn kept() -> String {
    format!("refs/remotes/origin/{LIST}")
}

/// In a clone without a list: the one saved on origin, when origin is the user's. True: taken over.
pub fn pick_up(repo: &Repo, args: &Args) -> Result<bool> {
    if repo.file.exists() || sha(repo, &kept())?.is_none() {
        return Ok(false);
    }
    super::note_answer(repo, args)?;
    let found = super::owner(repo)?;
    match found.mine {
        Some(true) => take_over(repo, true),
        Some(false) => Ok(false),
        None => stop(format!("Origin {} holds a saved list of this project.\n{}", found.url, super::ASK)),
    }
}

/// Paths under the old `.git/agent` become paths under this one.
fn moved(value: &mut Value, from: &str, to: &str) {
    match value {
        Value::String(said) if !from.is_empty() && said.contains(from) => *said = said.replace(from, to),
        Value::Array(all) => all.iter_mut().for_each(|each| moved(each, from, to)),
        Value::Object(all) => all.values_mut().for_each(|each| moved(each, from, to)),
        _ => {}
    }
}

fn write(file: &Path, data: &[u8]) -> Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(file, data)?;
    Ok(())
}

pub fn take_over(repo: &Repo, say: bool) -> Result<bool> {
    if repo.file.exists() || sha(repo, &kept())?.is_none() {
        return Ok(false);
    }
    let cwd = base(repo);
    fs::create_dir_all(&repo.home)?;
    let listed = git(repo.caller, &["ls-tree", "-r", "-z", "--full-tree", &kept()], &cwd)?;
    let (mut book, mut outside) = (Value::Null, Vec::new());
    for (about, name) in listed.split('\0').filter_map(|line| line.split_once('\t')) {
        let data = git_with(repo.caller, &["cat-file", "blob", about.rsplit(' ').next().unwrap_or("")], &cwd, &[], None)?.stdout;
        let name = os(name);
        let name = Path::new(&name);
        if name == Path::new("tasks.json") {
            book = serde_json::from_slice(&data).unwrap_or(Value::Null);
        } else if let Ok(rest) = name.strip_prefix("home") {
            write(&repo.home.join(rest), &data)?;
        } else if let Ok(rest) = name.strip_prefix("files") {
            // Never over a file that is here.
            if !cwd.join(rest).exists() {
                write(&cwd.join(rest), &data)?;
            }
        } else if let Ok(rest) = name.strip_prefix("outside") {
            write(&repo.home.join("kept/outside").join(rest), &data)?;
            outside.push(format!("/{}", path_text(rest)));
        }
    }
    if !book.is_object() {
        return stop(format!("The saved list on origin cannot be read ({LIST}). Tell the user."));
    }
    let home = book.text("home");
    moved(&mut book, &home, &path_text(&repo.home));
    let tags: Vec<String> = book.strs("tags").iter().map(|each| each.to_string()).collect();
    if let Some(book) = book.as_object_mut() {
        book.shift_remove("home");
        book.shift_remove("tags");
    }
    if let Some(tasks) = book.get_mut("tasks").and_then(Value::as_array_mut) {
        for task in tasks {
            // Nobody works on it here, and commits of the other computer may not be here.
            if task.str("state") == "running" {
                task["state"] = "open".into();
                task["slot"] = Value::Null;
            }
            if !matches!(task.str("state"), "accepted" | "dropped") {
                if let Some(task) = task.as_object_mut() {
                    task.shift_remove("brought");
                }
            }
        }
    }
    for (name, commit) in tags.iter().filter_map(|line| line.split_once(' ')) {
        git_with(repo.caller, &["tag", name, commit], &cwd, &[], None)?;
    }
    write(&repo.home.join("main"), repo.main.as_bytes())?;
    let open = book.list("tasks").iter().filter(|task| !matches!(task.str("state"), "accepted" | "dropped")).count();
    repo.change(|here| {
        *here = book;
        Ok(())
    })?;
    if !say {
        return Ok(true);
    }
    repo.caller.say(format!("Took over the list saved on origin: {open} tasks open. Each unfinished one starts from its branch."));
    if !outside.is_empty() {
        repo.caller.say(format!("Files from outside the project lie in {}. They belong at: {}", repo.home.join("kept/outside").display(), outside.join(", ")));
    }
    Ok(true)
}

/// The task's branch, made from the one saved on origin when there is no other. True: it is there now.
pub fn resume_from(repo: &Repo, task: &Value, branch: &str) -> Result<bool> {
    let book = repo.read()?;
    let Some(name) = book["saved"].as_object().into_iter().flatten().find(|(_, id)| id.as_i64() == Some(task.id())).map(|(name, _)| name.clone()) else { return Ok(false) };
    let Some(from) = sha(repo, &format!("refs/remotes/origin/{name}"))? else { return Ok(false) };
    git(repo.caller, &["branch", branch, &from], &base(repo))?;
    let since = git(repo.caller, &["merge-base", &repo.main, &from], &base(repo))?;
    repo.change(|book| {
        crate::repo::find_mut(book, task.id())?["brought"] = json!([since]);
        Ok(())
    })?;
    Ok(true)
}

/// Saved branches whose task is done, with all it landed in origin's main as last seen here.
fn due(repo: &Repo, book: &Value) -> Result<Vec<String>> {
    let main = format!("refs/remotes/origin/{}", repo.main);
    let mut due = Vec::new();
    'saved: for (name, id) in book["saved"].as_object().into_iter().flatten() {
        let Some(task) = book.list("tasks").iter().find(|task| Some(task.id()) == id.as_i64()) else { continue };
        if task.str("state") != "accepted" {
            continue;
        }
        for commit in task.strs("landed") {
            if sha(repo, &main)?.is_none() || !ancestor(repo, commit, &main)? {
                continue 'saved;
            }
        }
        due.push(name.clone());
    }
    Ok(due)
}

/// Asks nothing of the network here: what is due goes apart, and only once for each state of origin's main.
pub fn tidy_later(repo: &Repo, book: &mut Value) -> Result<()> {
    if !book["saved"].as_object().is_some_and(|saved| !saved.is_empty()) {
        return Ok(());
    }
    let due = due(repo, book)?;
    if due.is_empty() {
        return Ok(());
    }
    let mark = format!("{} {}", sha(repo, &format!("refs/remotes/origin/{}", repo.main))?.unwrap_or_default(), due.join(" "));
    if book.str("tidied") != mark {
        book["tidied"] = mark.into();
        let log = repo.home.join("logs");
        fs::create_dir_all(&log)?;
        crate::builder::apart(repo, false, None, &["wrap-up".into(), "tidy".into()], &base(repo), File::create(log.join("tidy.log"))?)?;
    }
    Ok(())
}

/// Deletes by name the branches that are due, and the list's when no other is left.
pub fn tidy(repo: &Repo) -> Result<()> {
    let _held = repo.lock("wrapup", "Another wrap-up works here now. Wait for it.", None)?;
    let book = repo.read()?;
    let due = due(repo, &book)?;
    if due.is_empty() {
        return Ok(());
    }
    let remote = items::remote(repo)?;
    let left = book["saved"].as_object().map_or(0, |saved| saved.len()) - due.len();
    let mut names = due.clone();
    names.extend((left == 0).then(|| LIST.to_string()));
    let mut gone = Vec::new();
    for name in names {
        if remote.saved.contains_key(&name) {
            let run = talk(repo, &["push", "-q", "origin", "--delete", &format!("refs/heads/{name}")])?;
            if !run.status.success() {
                repo.caller.warn(format!("{name} stays on origin: {}", short(&decode(&run.stderr), 200)));
                break; // The list's branch goes only after all others.
            }
            repo.caller.say(format!("Deleted {name} on origin: its task is done and in {}.", repo.main));
        }
        gone.push(name);
    }
    repo.change(|book| {
        for name in &gone {
            if let Some(saved) = book["saved"].as_object_mut() {
                saved.shift_remove(name);
            }
        }
        Ok(())
    })
}
