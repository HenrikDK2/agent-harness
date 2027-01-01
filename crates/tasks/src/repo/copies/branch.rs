//! The branches of a copy: what is unfinished, saved and given back.

use serde_json::{json, Value};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use crate::repo::{decode, dirty, find, find_mut, git, git_file, git_fine, git_in, git_with, moved_on, names, now, path as named, text, Fields, Repo, DAY};
use crate::{stop, Caller, Error, Result};
use super::*;

/// The last lines, indented. 12 where Python says nothing.
pub fn tail(text: &str, lines: usize) -> String {
    let kept: Vec<String> = text.split(['\n', '\r']).filter(|line| !line.trim().is_empty()).map(|line| line.chars().take(220).collect()).collect();
    let from = kept.len().saturating_sub(lines);
    kept[from..].iter().map(|line| format!("  {line}")).collect::<Vec<_>>().join("\n")
}

/// Git with more in its environment or on its input, and a refusal when it fails.
pub(crate) fn git_given(caller: &Caller, args: &[&str], cwd: &Path, env: &[(&str, &str)], given: Option<&[u8]>) -> Result<String> {
    let run = git_with(caller, args, cwd, env, given)?;
    if !run.status.success() {
        let said = if run.stderr.is_empty() { &run.stdout } else { &run.stderr };
        return stop(format!("git {} failed: {}", args[0], decode(said).trim()));
    }
    Ok(decode(&run.stdout).trim_end_matches('\n').to_string())
}

/// Whether git ends with 0.
pub(crate) fn git_ok(caller: &Caller, args: &[&str], cwd: &Path) -> Result<bool> {
    Ok(git_fine(caller, args, cwd)?.status.success())
}

/// What git printed, also when it failed, without the blanks around it.
pub(crate) fn git_said(caller: &Caller, args: &[&str], cwd: &Path) -> Result<String> {
    Ok(decode(&git_fine(caller, args, cwd)?.stdout).trim().to_string())
}

/// The name itself, or with the first free number behind it.
pub fn unused(caller: &Caller, name: &str, cwd: &Path) -> Result<String> {
    let (mut number, mut free) = (1, name.to_string());
    while git_ok(caller, &["rev-parse", "-q", "--verify", &format!("refs/heads/{free}")], cwd)? {
        number += 1;
        free = format!("{name}-{number}");
    }
    Ok(free)
}

pub fn within(caller: &Caller, commit: &str, tip: &str, path: &Path) -> Result<bool> {
    git_ok(caller, &["merge-base", "--is-ancestor", commit, tip], path)
}

/// The state of main that this copy is built on, also when the user has removed that from main since.
pub fn origin(caller: &Caller, task: &Value, path: &Path, main: &str) -> Result<String> {
    for each in task.strs("brought").into_iter().rev() {
        if within(caller, each, "HEAD", path)? {
            if !within(caller, each, main, path)? {
                return Ok(each.to_string());
            }
            break;
        }
    }
    git(caller, &["merge-base", main, "HEAD"], path)
}

pub fn conflicts(caller: &Caller, path: &Path) -> Result<Vec<String>> {
    names(caller, &["diff", "--name-only", "--diff-filter=U"], path)
}

/// The git operation that is half done in a folder, if any.
pub fn unfinished(caller: &Caller, path: &Path) -> Result<String> {
    let steps = [("MERGE_HEAD", "merge"), ("rebase-merge", "rebase"), ("rebase-apply", "rebase"), ("CHERRY_PICK_HEAD", "cherry-pick"), ("REVERT_HEAD", "revert"), ("BISECT_START", "bisect")];
    for (file, name) in steps {
        if git_file(caller, path, file)?.exists() {
            return Ok(name.into());
        }
    }
    Ok(String::new())
}

/// Keep a half-made merge on a branch of its own. The work itself goes back to before it.
fn undo_half(caller: &Caller, path: &Path, name: &str, branch: &str) -> Result<()> {
    let operation = unfinished(caller, path)?;
    if operation.is_empty() {
        return Ok(());
    }
    let file = git_file(caller, path, "agent-index")?;
    let file = text(&file);
    let index = [("GIT_INDEX_FILE", file.as_str())];
    git_given(caller, &["read-tree", "HEAD"], path, &index, None)?;
    git_given(caller, &["add", "-A"], path, &index, None)?;
    let written = git_given(caller, &["write-tree"], path, &index, None)?;
    let commit = git(caller, &["commit-tree", &written, "-p", "HEAD", "-m", &format!("Half a {operation}: {name}")], path)?;
    let free = unused(caller, &format!("{branch}-half-merged"), path)?;
    git(caller, &["branch", &free, &commit], path)?;
    git(caller, &[&operation, if operation == "bisect" { "reset" } else { "--abort" }], path)?;
    Ok(())
}

/// Commit whatever is unfinished in a copy, so nothing is ever lost.
pub(super) fn save_leftovers(caller: &Caller, path: &Path, name: &str, branch: &str) -> Result<()> {
    undo_half(caller, path, name, branch)?;
    if !dirty(caller, path, &[])?.is_empty() {
        git(caller, &["add", "-A", "--sparse"], path)?;
        let left = names(caller, &["diff", "--name-only", "--ignore-submodules=none"], path)?;
        if !left.is_empty() {
            return stop(format!("Unsaved work inside {}, which is a repository of its own", left.join(", ")));
        }
        git(caller, &["commit", "-q", "--no-verify", "--allow-empty", "-m", &format!("Unfinished: {name}")], path)?;
        if git(caller, &["branch", "--show-current"], path)?.is_empty() {
            let free = unused(caller, branch, path)?;
            git(caller, &["branch", &free], path)?;
        }
    }
    if git_file(caller, path, "sequencer")?.exists() {
        // Else the next task here cannot pick commits.
        git_fine(caller, &["cherry-pick", "--quit"], path)?;
    }
    Ok(())
}

/// Put the task's own branch in its copy. Safe to repeat after a crash at any point.
pub fn settle(repo: &Repo, task: &Value, clean: bool, same: bool) -> Result<()> {
    let caller = repo.caller;
    let (path, branch) = (repo.slot(task.text("slot")), format!("agent-work/{}", task.id()));
    if same && path.join(".git").exists() {
        match tidy(caller, &path).and_then(|()| own_branch(repo, task, &path, false)) {
            Ok(()) | Err(Error::Stop(_)) => {}
            failed => return failed,
        }
    }
    if path.join(".git").exists() && git_said(caller, &["branch", "--show-current"], &path)? == branch {
        return Ok(());
    }
    prepare(repo, &path, &repo.main, true)?;
    let mut exists = git_ok(caller, &["rev-parse", "-q", "--verify", &format!("refs/heads/{branch}")], &path)?;
    if exists && clean {
        // Keep the old try to look at.
        let free = unused(caller, &format!("{branch}-try"), &path)?;
        git(caller, &["branch", "-m", &branch, &free], &path)?;
        exists = false;
    } else if !exists {
        exists = crate::wrap::resume_from(repo, task, &branch)?;
    }
    if !exists {
        repo.change(|book| {
            let head = git(caller, &["rev-parse", "HEAD"], &path)?;
            find_mut(book, task.id())?["brought"] = json!([head]);
            Ok(())
        })?;
    }
    let new: &[&str] = if exists { &[] } else { &["-b"] };
    git(caller, &[&["checkout", "-q", "--ignore-other-worktrees"], new, &[&branch]].concat(), &path)?;
    git(caller, &["clean", "-qfd"], &path)?; // All work is saved. What is left was ignored for the task before, such as packages, and is not for this one.
    fresh_submodules(repo, &path, true)
}

/// Agents like to make branches. What they made there moves to the task's branch. What was not made for this task
/// never does: `done` refuses it (strict), and otherwise it is kept on a branch of its own.
/// With `strict` it may open the list itself, so then not inside `change`.
pub fn own_branch(repo: &Repo, task: &Value, path: &Path, strict: bool) -> Result<()> {
    let caller = repo.caller;
    let branch = format!("agent-work/{}", task.id());
    let showing = || git(caller, &["branch", "--show-current"], path);
    if !strict && showing()? != branch {
        // Else the half-made merge hides the branch that it is made on.
        undo_half(caller, path, &format!("task {}", task.id()), &branch)?;
    }
    let current = showing()?;
    let mut operation = unfinished(caller, path)?;
    let steps = git_file(caller, path, "sequencer/todo")?;
    if strict && (operation == "rebase" || operation == "bisect" || steps.exists()) {
        // Only some of the commits are there now.
        if operation.is_empty() {
            operation = if fs::read(&steps)?.starts_with(b"revert") { "revert".into() } else { "cherry-pick".into() };
        }
        let go_on = if operation == "bisect" {
            String::new()
        } else {
            format!(
                "Solve what is in conflict, then: {0} add -A && {0} -c core.editor=true {operation} --continue\nRepeat that until it is finished. Or ",
                git_in(path)
            )
        };
        return stop(format!(
            "A {operation} is half done in your copy, so part of your work is missing there.\n{go_on}undo it: {} {operation} {}\nThen run the same `done` again.",
            git_in(path),
            if operation == "bisect" { "reset" } else { "--abort" }
        ));
    }
    if !operation.is_empty() || current == branch && !strict {
        return Ok(());
    }
    let exists = git_ok(caller, &["rev-parse", "-q", "--verify", &format!("refs/heads/{branch}")], path)?;
    let behind = exists && !git_ok(caller, &["merge-base", "--is-ancestor", &branch, "HEAD"], path)?;
    let not_main = format!("^{}", repo.main);
    let not_origin = format!("^{}", origin(caller, task, path, &repo.main)?);
    let not_branch = format!("^{branch}");
    let mut log = vec!["log", "--format=%ct", "HEAD", &not_main, &not_origin];
    if exists && !strict {
        log.push(&not_branch);
    }
    // A group brings its members' work, which is older than the group.
    let members: Vec<String> = task["group_merge"].as_object().into_iter().flatten().filter(|(_, each)| each.is("tip")).map(|(_, each)| format!("^{}", each.str("tip"))).collect();
    if !members.is_empty() {
        log.insert(1, "--ignore-missing");
        log.extend(members.iter().map(String::as_str));
    }
    let made: Vec<i64> = git(caller, &log, path)?.split_whitespace().filter_map(|when| when.parse().ok()).collect();
    // `began`: when another machine did, whose unfinished work came along.
    let began = if task.is("began") { task.num("began") } else { task.list("tries").first().map_or(0.0, |first| first.num("at")) } as i64;
    let foreign = made.iter().any(|&when| when < began) && !task.is("mixed");
    if !behind && !foreign {
        if current != branch {
            git(caller, &["checkout", "-q", "--ignore-other-worktrees", "-B", &branch], path)?;
        }
    } else if strict {
        if behind {
            return stop(format!(
                "Your copy has {} checked out, which lacks work that you saved on {branch}.\nGo back: {1} checkout {branch}\nThen run the same `done` again. Need something from the other place? {1} cherry-pick COMMIT",
                if current.is_empty() { "an older commit" } else { &current },
                git_in(path)
            ));
        }
        repo.change(|book| {
            find_mut(book, task.id())?["mixed"] = true.into();
            Ok(())
        })?;
        return stop(format!(
            "Your copy holds commits from before this task, so someone else's: {0} log {1}..HEAD\nLeave them out: {0} checkout -B {branch} {1}, then {0} cherry-pick only your own commits, then run the same `done` again.\nDid the user ask for exactly those commits? Then only run `done` again. The judge is told.",
            git_in(path),
            repo.main
        ));
    } else if foreign || !dirty(caller, path, &[])?.is_empty() || !made.is_empty() {
        let free = unused(caller, &format!("{branch}-other"), path)?;
        git(caller, &["checkout", "-q", "-b", &free], path)?;
    }
    Ok(())
}

/// Free the copy. The unfinished work stays on the task's branch.
pub fn release(repo: &Repo, task: &mut Value) -> Result<()> {
    let caller = repo.caller;
    let path = task.is("slot").then(|| repo.slot(task.text("slot")));
    let number = task.text("slot");
    task["slot"] = Value::Null;
    let Some(path) = path else { return Ok(()) };
    crate::outlive::end(repo, task.id());
    crate::room::end_left(&repo.home.join("logs"), &number);
    super::disk::task_ended(repo, &number, task);
    remove(&repo.scratch(number));
    if !path.join(".git").exists() {
        return Ok(());
    }
    let saved = (|| {
        tidy(caller, &path)?;
        own_branch(repo, task, &path, false)?;
        let mut made = Vec::new();
        for name in task.strs("made") {
            if names(caller, &["ls-files", "--", name], &path)?.is_empty() {
                made.push(name.to_string());
            }
        }
        set_apart(repo, task, &path, &made)?;
        save_leftovers(caller, &path, &format!("task {}", task.id()), &format!("agent-work/{}", task.id()))?;
        git(caller, &["checkout", "-q", "--detach"], &path)?;
        Ok(())
    })();
    match saved {
        Err(Error::Stop(_)) => task["kept"] = set_aside(caller, &path)?.into(),
        done => return done,
    }
    Ok(())
}

/// Finished work that cannot land yet. It is not a failed try. Never takes a copy from someone who began anew.
/// `more` is an object with the task's other new fields.
pub fn put_back(repo: &Repo, book: &mut Value, was: &Value, state: &str, needs: Option<i64>, more: Value) -> Result<()> {
    if moved_on(book, was)? {
        let task = find(book, was.id())?;
        return stop(format!("Task {} is {} now. Report that and stop.", task.id(), task.str("state")));
    }
    let task = find_mut(book, was.id())?;
    release(repo, task)?;
    task["state"] = state.into();
    if let Value::Object(more) = more {
        for (key, value) in more {
            task[key.as_str()] = value;
        }
    }
    if let Some(needs) = needs.filter(|&needs| needs != 0) {
        let list = task.list_mut("needs");
        if !list.iter().any(|each| each.as_i64() == Some(needs)) {
            list.push(needs.into());
        }
    }
    Ok(())
}

/// When this task last showed life: a command, a running check or proof, or an edit in its copy or the live folders.
pub fn last_sign(repo: &Repo, task: &Value) -> Result<f64> {
    // Its copy is not here, and quiet is all that can be seen of it: it never counts as gone.
    if crate::wrap::away::is_away(task) {
        return Ok(now());
    }
    let (seen, path) = (task.num("seen"), repo.slot(task.text("slot")));
    let running = format!("running-{}-", task.id());
    let mut files: Vec<PathBuf> = fs::read_dir(repo.home.join("logs"))
        .map(|logs| logs.flatten().filter(|log| log.file_name().as_bytes().starts_with(running.as_bytes())).map(|log| log.path()).collect())
        .unwrap_or_default();
    match dirty(repo.caller, &path, &[]) {
        Ok(found) => files.extend(found.iter().map(|name| path.join(named(name)))),
        Err(Error::Stop(_) | Error::Fault(_)) => {}
        Err(other) => return Err(other),
    }
    let direct = repo.config().direct.clone();
    if let Some(checkout) = repo.checkout() {
        // Others edit there too, so not for ever.
        if !direct.is_empty() && now() - seen < DAY / 3.0 {
            let folders: Vec<&str> = direct.iter().map(String::as_str).collect();
            files.extend(dirty(repo.caller, &checkout, &folders)?.iter().map(|name| checkout.join(named(name))));
        }
    }
    Ok(files.iter().filter_map(|file| fs::metadata(file).ok()).map(|about| about.mtime() as f64 + about.mtime_nsec() as f64 / 1e9).fold(seen, f64::max))
}
