//! Committing a copy and bringing main into it.

use regex::{Regex, RegexBuilder};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;
use crate::checks::tell_made;
use crate::copies::{
    conflicts, fresh_submodules, git_ok, git_said, marked, origin, set_apart, within,
};
use crate::repo::{
    event, find_mut, git, git_file, git_fine, git_in, git_with, names, path as named, quote, text, Fields, Repo,
};
use crate::{stop, Error, Result};
use super::*;

/// `shlex.join`.
pub(super) fn quoted(words: &[String]) -> String {
    words.iter().map(|word| quote(word)).collect::<Vec<_>>().join(" ")
}

pub(super) fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|each| each.to_string()).collect()
}

// ---------------------------------------------------------------- the worker's copy

/// What the user answered, the last time they were asked about this file.
fn answer(task: &Value, name: &str) -> Result<String> {
    let pattern = format!(r"May I commit {}\?.*?\nThe user answered:\W*([^\n]*)", regex::escape(name));
    let asked = RegexBuilder::new(&pattern).dot_matches_new_line(true).build().map_err(|why| Error::Fault(why.to_string()))?;
    let words = task.strs("words").join("\n");
    Ok(asked.captures_iter(&words).last().map_or(String::new(), |found| found[1].to_string()))
}

fn pattern(text: &str) -> Result<Regex> {
    Regex::new(text).map_err(|why| Error::Fault(why.to_string()))
}

/// A clear yes: it begins with one, and nothing after it takes it back.
fn agreed(answer: &str) -> Result<bool> {
    let yes = pattern(r"(?i)^(?:yes|yeah|yep|ok|okay|sure|fine|go ahead)\b")?;
    let but = pattern(r"(?i)\b(?:no|not|never|but|don.?t|instead|except)\b")?;
    Ok(yes.is_match(answer) && !but.is_match(answer))
}

fn denied(answer: &str) -> Result<bool> {
    Ok(pattern(r"(?i)^(?:no|nope|never|don.?t|do not)\b")?.is_match(answer) && !pattern(r"(?i)^no problem")?.is_match(answer))
}

/// Everything in the copy belongs to the task, except files its proof wrote and conflicts nobody decided.
pub fn commit_copy(repo: &Repo, task: &mut Value, path: &Path, message: &str) -> Result<()> {
    let caller = repo.caller;
    let open = conflicts(caller, path)?;
    let both = marked(path, &open);
    if !both.is_empty() {
        return stop(format!("Still in conflict: {}. Edit both versions into one, then run `done` again.", both.join(", ")));
    }
    // Without marks: one side deleted it, or it is still as git left it, such as a picture. Also from a merge or revert of the worker's own.
    let version = |side: u8, name: &str| git_said(caller, &["rev-parse", "-q", "--verify", &format!(":{side}:{name}")], path);
    let mut undecided = Vec::new();
    for name in &open {
        let (ours, theirs) = (version(2, name)?, version(3, name)?);
        let left = ours.is_empty() || theirs.is_empty() || {
            let now = blobs(caller, path, std::slice::from_ref(name))?;
            let object = now.get(name).and_then(|entry| entry[1].as_str()).unwrap_or("");
            object.is_empty() || object == ours
        };
        if left {
            undecided.push(name.clone());
        }
    }
    if !undecided.is_empty() {
        return stop(format!("{}\nThen run the same `done` again.", pick(path, &undecided)));
    }
    let staged: BTreeSet<String> = names(caller, &["diff", "--cached", "--name-only"], path)?.into_iter().collect();
    git(caller, &["add", "-A", "--sparse"], path)?;
    // Compare with where the task began: an earlier try may have saved such files on the branch.
    let began = origin(caller, task, path, &repo.main)?;
    let new = names(caller, &["diff", "--cached", "--name-only", "--diff-filter=A", &began], path)?;
    let committed = names(caller, &["diff", "--name-only", "--diff-filter=A", &began, "HEAD"], path)?; // By the worker. The tool never saves such files.
    let wanted: BTreeSet<String> = staged.iter().chain(&committed).filter(|name| task.strs("made").contains(&name.as_str())).cloned().collect();
    if !wanted.is_empty() {
        let kept: Vec<Value> = task.list("made").iter().filter(|name| !name.as_str().is_some_and(|name| wanted.contains(name))).cloned().collect();
        repo.change(|book| {
            find_mut(book, task.id())?["made"] = kept.clone().into();
            Ok(())
        })?;
        task["made"] = kept.into();
        caller.say(format!("The check or proof wrote these, but you added them, so they land too: {}", wanted.iter().take(20).cloned().collect::<Vec<_>>().join(", ")));
    }
    let made: Vec<String> = task.strs("made").into_iter().filter(|name| new.iter().any(|each| each == name)).map(String::from).collect();
    if !made.is_empty() {
        let mut args = vec!["rm", "-q", "--cached", "--"];
        args.extend(made.iter().map(String::as_str));
        git(caller, &args, path)?;
        let told = tell_made(repo, task)?;
        if !told.is_empty() {
            return stop(format!("{}\nThen run the same `done` again.", told.trim()));
        }
        let folder = set_apart(repo, task, path, &made)?;
        let shown: Vec<&str> = made.iter().take(20).map(String::as_str).collect();
        caller.say(format!("Left out, because the check or proof wrote them: {}. They are now in {}", shown.join(", "), text(&folder)));
    }
    // A sample key for a test may land once the user has answered about it. The worker and the judge see the answer.
    let mut secrets = Vec::new();
    for name in &new {
        if !made.contains(name) && secret(name) && !agreed(&answer(task, name)?)? {
            secrets.push(name.clone());
        }
    }
    let mut ignored = Vec::new();
    for name in &secrets {
        let literal = [("GIT_LITERAL_PATHSPECS", "0")];
        if git_with(caller, &["check-ignore", "-q", "--no-index", "--", name], path, &literal, None)?.status.success() {
            ignored.push(name.as_str());
        }
    }
    if !ignored.is_empty() {
        let mut args = vec!["rm", "-q", "--cached", "--"];
        args.extend(&ignored);
        git(caller, &args, path)?;
    }
    let secrets: Vec<&String> = secrets.iter().filter(|name| !ignored.contains(&name.as_str())).collect();
    if !secrets.is_empty() {
        let (mut unclear, mut said) = (None, String::new());
        for name in &secrets {
            let answered = answer(task, name)?;
            if unclear.is_none() && !denied(&answered)? {
                unclear = Some(name.as_str());
            }
            if !answered.is_empty() {
                said += &format!("\nAbout {name} the user said: {answered}");
            }
        }
        let needed = unclear.map_or(String::new(), |unclear| {
            format!(
                "\nNeeded? agent task ask {} \"May I commit {unclear}? (exactly yes or no)\" --only publish   and only after a yes: {} add -f {}",
                called(task),
                git_in(path),
                quote(unclear)
            )
        });
        let listed: Vec<&str> = secrets.iter().map(|name| name.as_str()).collect();
        return stop(format!("These look like secrets: {}. Not needed on {}? Delete them, or add them to .gitignore.{said}{needed}", listed.join(", "), repo.main));
    }
    own_repositories(repo, task, path, &began, &staged)?;
    if !names(caller, &["diff", "--cached", "--name-only"], path)?.is_empty() || git_file(caller, path, "MERGE_HEAD")?.exists() {
        git(caller, &["commit", "-q", "--no-verify", "--allow-empty", "-m", message], path)?;
    }
    Ok(())
}

fn pick(path: &Path, files: &[String]) -> String {
    format!(
        "Git cannot join these, so choose. Yours: {0} checkout --ours -- FILE   The other side's: the same with --theirs. Or write a new one. Then: {0} add FILE\nDid one side delete it (`does not have our version`, or `their version`)? To keep it deleted: {0} rm FILE\n  {1}",
        git_in(path),
        files.join("\n  ")
    )
}

/// `re.escape`, for git's own patterns.
fn literal(name: &str) -> String {
    let mut found = String::new();
    for c in name.chars() {
        if "()[]{}?*+-|^$\\.&~# \t\n\r\u{b}\u{c}".contains(c) {
            found.push('\\');
        }
        found.push(c);
    }
    found
}

/// A submodule's work must be saved where others can get it, or main would point to nothing.
fn own_repositories(repo: &Repo, task: &Value, path: &Path, began: &str, staged: &BTreeSet<String>) -> Result<()> {
    let caller = repo.caller;
    let left = names(caller, &["diff", "--name-only", "--ignore-submodules=none"], path)?; // `git add` takes everything else.
    if !left.is_empty() {
        return stop(format!("These are repositories of their own with unsaved work: {}. Commit it inside them first.", left.join(", ")));
    }
    for line in git(caller, &["diff", "--cached", "--raw", "--abbrev=40", "--no-renames", began], path)?.lines() {
        let (about, name) = line.split_once('\t').unwrap_or((line, ""));
        let [_, mode, was, commit, _] = about.split_whitespace().collect::<Vec<_>>()[..] else { continue };
        let gone = |object: &str| object.trim_matches('0').is_empty();
        if mode == "160000" && gone(was) && !git_ok(caller, &["config", "-f", ".gitmodules", "--get-regexp", r"\.path$", &format!("^{}$", literal(name))], path)? {
            git(caller, &["reset", "-q", "--", name], path)?;
            return stop(format!("{name} is another git repository inside your copy. Move it out of the copy. Part of the work? Then add it with `git submodule add`."));
        }
        let folder = path.join(named(name));
        if mode != "160000" || !folder.join(".git").exists() {
            continue;
        }
        let merging = git_said(caller, &["rev-parse", "-q", "--verify", &format!("MERGE_HEAD:{name}")], path)?;
        let (theirs, inside) = (if merging.is_empty() { was } else { &merging }, git_in(&folder));
        let meant = staged.contains(name) || !merging.is_empty() && commit == git_said(caller, &["rev-parse", "-q", "--verify", &format!("HEAD:{name}")], path)?;
        if !gone(theirs) && (theirs != was || !meant) && !git_ok(caller, &["merge-base", "--is-ancestor", theirs, commit], &folder)? {
            git(caller, &["reset", "-q", "--", name], path)?;
            let surely = if merging.is_empty() { format!("Meant? {0} add {name} && {0} reset -q --soft {began}\n", git_in(path)) } else { String::new() };
            return stop(format!(
                "{name} is a repository of its own. This would take it back to an older version, or lose what main has there. First: {inside} fetch\nNot meant? {inside} checkout -q {theirs}\nBoth moved it? {inside} merge {theirs}   and push that.\n{surely}Then run the same `done` again."
            ));
        }
        if git_fine(caller, &["branch", "-r", "--contains", commit], &folder)?.stdout.is_empty() {
            return stop(format!(
                "{name} is a repository of its own, and its new commit exists only in your copy. It must be pushed there first. Not allowed to? agent task ask {} \"May I push {name}?\" --only publish",
                called(task)
            ));
        }
    }
    Ok(())
}

pub fn bring_in_main(repo: &Repo, task: &mut Value, path: &Path, base: &str) -> Result<()> {
    let caller = repo.caller;
    let (mut source, begun) = (base.to_string(), origin(caller, task, path, base)?);
    if !within(caller, &begun, base, path)? {
        // The user removed it from main since, and a plain merge would put it back.
        let tree_of = |commit: &str| git(caller, &["rev-parse", &format!("{commit}^{{tree}}")], path);
        let there = tree_of(base)?;
        source = if tree_of(&begun)? == there {
            begun.clone()
        } else {
            git(caller, &["commit-tree", &there, "-p", &begun, "-m", &format!("{} as it is now", repo.main)], path)?
        };
    }
    let failed = !git_ok(caller, &["merge", "-q", "--no-edit", "--no-autostash", &source], path)?;
    let mut brought = if failed { task.list("brought").to_vec() } else { Vec::new() };
    brought.push(source.into());
    repo.change(|book| {
        find_mut(book, task.id())?["brought"] = brought.clone().into();
        Ok(())
    })?;
    task["brought"] = brought.into();
    fresh_submodules(repo, path, false)?; // Also with a conflict, or the next `git add` takes them back to the old commit.
    if !failed {
        return Ok(());
    }
    let clash = conflicts(caller, path)?;
    if clash.is_empty() {
        return stop(format!("Git could not bring in {0}. See why: {1} merge {0}", repo.main, git_in(path)));
    }
    let both = marked(path, &clash);
    let (joined, choose): (Vec<String>, Vec<String>) = clash.into_iter().partition(|name| both.contains(name));
    repo.change(|book| {
        if !task.is("sent_back") {
            // Else the builder has counted it.
            event(book, "conflict", json!({"task": task.id()}));
        }
        Ok(())
    })?;
    let mut said = format!("{} changed the same lines or files.\n", repo.main);
    if !joined.is_empty() {
        said += &format!(
            "Both versions are now in these files in {}. Edit them into one that keeps both intentions:\n  {}\nIs one side right as a whole? Then also: {} add FILE\n",
            text(&path),
            joined.join("\n  "),
            git_in(path)
        );
    }
    if !choose.is_empty() {
        said += &(pick(path, &choose) + "\n");
    }
    stop(said + "Then run the same `done` again.")
}
