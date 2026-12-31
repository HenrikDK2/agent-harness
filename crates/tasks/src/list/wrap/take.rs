//! A clone without a list takes the saved one over; a task starts from its branch; and when a task is done and in
//! origin's main, its branch goes.

use serde_json::{json, Value};
use std::fs::{self, File};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;

use super::files::source;
use super::{ancestor, base, items, path_text, save, sha, talk, Args, LIST};
use crate::repo::{decode, git, git_fine, git_with, os, short, Fields, Repo};
use crate::{stop, Result};

fn kept_ref() -> String {
    format!("refs/remotes/origin/{LIST}")
}

/// In a clone without a list: the one saved on origin, when origin is the user's. True: taken over.
pub fn pick_up(repo: &Repo, args: &Args) -> Result<bool> {
    if repo.file.exists() || sha(repo, &kept_ref())?.is_none() {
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

fn write(file: &Path, data: &[u8], mode: &str) -> Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    if mode == "120000" {
        let _ = fs::remove_file(file);
        symlink(os(&decode(data)), file)?;
        return Ok(());
    }
    fs::write(file, data)?;
    if mode == "100755" {
        fs::set_permissions(file, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

pub fn take_over(repo: &Repo, say: bool) -> Result<bool> {
    if repo.file.exists() || sha(repo, &kept_ref())?.is_none() {
        return Ok(false);
    }
    let cwd = base(repo);
    fs::create_dir_all(&repo.home)?;
    let listed = git(repo.caller, &["ls-tree", "-r", "-z", "--full-tree", &kept_ref()], &cwd)?;
    let (mut book, mut outside, mut kept) = (Value::Null, Vec::new(), false);
    for (about, name) in listed.split('\0').filter_map(|line| line.split_once('\t')) {
        let mode = about.split(' ').next().unwrap_or("");
        let data = git_with(repo.caller, &["cat-file", "blob", about.rsplit(' ').next().unwrap_or("")], &cwd, &[], None)?.stdout;
        let name = os(name);
        let name = Path::new(&name);
        if name == Path::new("tasks.json") {
            book = serde_json::from_slice(&data).unwrap_or(Value::Null);
        } else if name.starts_with("tags") {
            git_with(repo.caller, &["hash-object", "-t", "tag", "-w", "--stdin"], &cwd, &[], Some(&data))?;
        } else if let Ok(rest) = name.strip_prefix("home") {
            write(&repo.home.join(rest), &data, mode)?;
        } else if let Ok(rest) = name.strip_prefix("files") {
            // Never over a file that is here.
            let file = cwd.join(rest);
            if file.symlink_metadata().is_err() {
                write(&file, &data, mode)?;
            } else if fs::read(&file).is_ok_and(|here| here != data) {
                kept = true;
            }
        } else if let Ok(rest) = name.strip_prefix("outside") {
            write(&repo.home.join("kept/outside").join(rest), &data, mode)?;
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
            // Nobody works on it here, and commits of the other computer are only on its saved branch. What is on
            // main and waits for a judge stays.
            if matches!(task.str("state"), "running" | "queued" | "building") || task.str("state") == "judging" && !task.is("landed") {
                task["state"] = "open".into();
                task["slot"] = Value::Null;
                super::away::forget(task);
            }
            if task.is("last_pictures") {
                let there: Vec<Value> = task.strs("last_pictures").into_iter().filter(|file| Path::new(&os(file)).is_file()).map(Value::from).collect();
                task["last_pictures"] = there.into();
            }
            if !matches!(task.str("state"), "accepted" | "dropped") {
                if let Some(task) = task.as_object_mut() {
                    task.shift_remove("brought");
                }
            }
        }
    }
    let mut lost = Vec::new();
    for (name, object) in tags.iter().filter_map(|line| line.split_once(' ')) {
        let full = format!("refs/tags/{name}");
        let there = git_fine(repo.caller, &["rev-parse", "-q", "--verify", &full], &cwd)?;
        let same = if there.status.success() {
            decode(&there.stdout).trim() == object
        } else {
            git_with(repo.caller, &["update-ref", &full, object], &cwd, &[], None)?.status.success()
        };
        if !same {
            lost.push(name.to_string());
        }
    }
    for name in book.strs("empty") {
        let _ = fs::create_dir_all(source(repo, name));
    }
    // What is deleted on origin is only what was taken over here, as it was.
    if !book["tips"].is_object() {
        book["tips"] = json!({});
    }
    book["tips"][LIST] = sha(repo, &kept_ref())?.unwrap_or_default().into();
    if kept || !lost.is_empty() {
        book["keeps_list"] = true.into();
    }
    write(&repo.home.join("main"), repo.main.as_bytes(), "")?;
    let open = book.list("tasks").iter().filter(|task| !matches!(task.str("state"), "accepted" | "dropped")).count();
    repo.change(|here| {
        *here = book;
        Ok(())
    })?;
    if !say {
        return Ok(true);
    }
    repo.caller.say(format!("Took over the list saved on origin: {open} tasks open. Each unfinished one starts from its branch."));
    if !lost.is_empty() {
        repo.caller.say(format!("These tags could not be restored: {}.", lost.join(", ")));
    }
    if !outside.is_empty() {
        repo.caller.say(format!("Files from outside the project lie in {}. They belong at: {}", repo.home.join("kept/outside").display(), outside.join(", ")));
    }
    Ok(true)
}

/// The task's branch, made from the one saved on origin when there is no other. True: it is there now.
pub fn resume_from(repo: &Repo, task: &Value, branch: &str) -> Result<bool> {
    let book = repo.read()?;
    let mut name = book["saved"].as_object().into_iter().flatten().find(|(_, id)| id.as_i64() == Some(task.id())).map(|(name, _)| name.clone());
    // A save that was killed may have pushed it before the list named it.
    if name.is_none() && book["tips"].is_object() {
        let start = format!("refs/remotes/origin/unfinished/{}", task.id());
        let found = git(repo.caller, &["for-each-ref", "--format=%(refname:lstrip=3)", &start, &format!("{start}-*")], &base(repo))?;
        name = found.lines().next().map(str::to_string);
    }
    let Some(name) = name else { return Ok(false) };
    let Some(from) = sha(repo, &format!("refs/remotes/origin/{name}"))? else { return Ok(false) };
    git(repo.caller, &["branch", branch, &from], &base(repo))?;
    let since = git(repo.caller, &["merge-base", &repo.main, &from], &base(repo))?;
    repo.change(|book| {
        crate::repo::find_mut(book, task.id())?["brought"] = json!([since]);
        // The commit that the work goes on from, and so all that may be deleted on origin once it is done.
        if book["tips"].is_object() {
            book["tips"][name.as_str()] = from.as_str().into();
            for key in ["saved", "had"] {
                if !book[key].is_object() {
                    book[key] = json!({});
                }
            }
            book["had"][name.as_str()] = from.as_str().into();
            book["saved"][name.as_str()] = task.id().into();
        }
        Ok(())
    })?;
    Ok(true)
}

/// Saved branches whose task is done, with all it landed in origin's main as last seen here.
fn due(repo: &Repo, book: &Value) -> Result<Vec<String>> {
    let main = format!("refs/remotes/origin/{}", repo.main);
    let mut due = Vec::new();
    'saved: for (name, task) in done(book) {
        for commit in task.strs("landed") {
            if sha(repo, &main)?.is_none() || !ancestor(repo, commit, &main)? {
                continue 'saved;
            }
        }
        due.push(name.clone());
    }
    Ok(due)
}

/// Saved branches whose task is done, as the list says alone.
fn done(book: &Value) -> impl Iterator<Item = (&String, &Value)> {
    let tasks = book.list("tasks");
    book["saved"].as_object().into_iter().flatten().filter_map(move |(name, id)| {
        let task = tasks.iter().find(|task| Some(task.id()) == id.as_i64())?;
        (task.str("state") == "accepted").then_some((name, task))
    })
}

/// Where origin's main was last seen, read from git's files: this is asked at every look at the list.
fn seen_main(repo: &Repo) -> Result<String> {
    let common = repo.home.parent().unwrap_or(&repo.home);
    let full = format!("refs/remotes/origin/{}", repo.main);
    if !common.join("reftable").is_dir() {
        if let Ok(said) = fs::read_to_string(common.join(os(&full))) {
            return Ok(said.trim().to_string());
        }
        let packed = fs::read_to_string(common.join("packed-refs")).unwrap_or_default();
        if let Some(found) = packed.lines().filter_map(|line| line.split_once(' ')).find(|(_, name)| *name == full) {
            return Ok(found.0.to_string());
        }
    }
    Ok(sha(repo, &full)?.unwrap_or_default())
}

/// Asks nothing of the network here, and starts git only once for each state of what is done and of origin's main:
/// what is due goes apart.
pub fn tidy_later(repo: &Repo, book: &mut Value) -> Result<()> {
    let waiting: Vec<String> = done(book).map(|(name, task)| format!("{name} {}", task.strs("landed").join(" "))).collect();
    if waiting.is_empty() {
        return Ok(());
    }
    let mark = format!("{} {}", seen_main(repo)?, waiting.join(" "));
    if book.str("tidied") == mark {
        return Ok(());
    }
    book["tidied"] = mark.into();
    if !due(repo, book)?.is_empty() {
        let log = repo.home.join("logs");
        fs::create_dir_all(&log)?;
        crate::builder::apart(repo, false, None, &["wrap-up".into(), "tidy".into()], &base(repo), File::create(log.join("tidy.log"))?)?;
    }
    Ok(())
}

/// Deletes by name the branches that are due, and the list's when no other is left and all it holds was taken over. A
/// task's only while origin has the exact commit that this work had (`had`), the list's the one last noted: else somebody
/// put work on it.
pub fn tidy(repo: &Repo) -> Result<()> {
    let _held = repo.lock("wrapup", "Another wrap-up works here now. Wait for it.", None)?;
    let book = repo.read()?;
    if done(&book).next().is_none() {
        return Ok(());
    }
    // Fetched first: main may have been taken back there.
    let remote = items::remote(repo)?;
    let due = due(repo, &book)?;
    if due.is_empty() {
        return Ok(());
    }
    let left = book["saved"].as_object().map_or(0, |saved| saved.len()) - due.len();
    let mut names = due.clone();
    names.extend((left == 0 && !book.is("keeps_list")).then(|| LIST.to_string()));
    let (mut gone, mut stays) = (Vec::new(), false);
    for name in names {
        if name == LIST && stays {
            break; // The list's branch goes only after all others.
        }
        if remote.saved.contains_key(&name) {
            // Nothing noted: git then deletes nothing that is there.
            let noted = if name == LIST { &book["tips"] } else { &book["had"] };
            let lease = format!("--force-with-lease=refs/heads/{name}:{}", noted.str(&name));
            let delete = format!(":refs/heads/{name}");
            let run = talk(repo, &[&save::PUSH[..], &[lease.as_str(), delete.as_str()]].concat())?;
            if !run.status.success() {
                repo.caller.warn(format!("{name} stays on origin: it is not at the commit that this work had. {}", short(&decode(&run.stderr), 200)));
                stays = true;
                continue;
            }
            repo.caller.say(format!("Deleted {name} on origin: its task is done and in {}.", repo.main));
        }
        gone.push(name);
    }
    repo.change(|book| {
        for name in &gone {
            for key in ["saved", "tips", "had"] {
                if let Some(all) = book[key].as_object_mut() {
                    all.shift_remove(name);
                }
            }
        }
        Ok(())
    })
}
