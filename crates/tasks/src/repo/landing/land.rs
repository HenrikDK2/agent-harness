//! Landing: the check and the proofs under the lock, and waiting for people.

use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use crate::checks::{check, checking_files, fingerprint, remark, rewritten, rules_changed, same_pictures, take_proof, tell_made, wait_for_repair, DOUBT};
use crate::copies::{
    marked, no_link_on_the_way, origin, put_back, set_apart, submodules,
    with_live_files,
};
use crate::repo::{
    decode, dirty, event, find_mut, git, git_fine, git_in, names, parse_config, path as named, quote, text, Fields, Lock, Repo,
    CONFIG,
};
use crate::workflows::flow;
use crate::{stop, Caller, Error, Later, Result};
use super::*;

// ---------------------------------------------------------------- landing

/// The proof's result (null: none), once the change is on main.
pub fn land(repo: &Repo, task: &mut Value, path: &Path, message: &str, live: &[String]) -> Result<Value> {
    if let Some(shown) = attempt(repo, task, path, message, live, false)? {
        return Ok(shown);
    }
    // Main moved during the check, so check again on top of it. Other tasks wait meanwhile. People do not, so a
    // commit of theirs that touches none of these files does not start the check yet again.
    let _held = in_line(repo, task, path, live)?;
    for _ in 0..5 {
        if let Some(shown) = attempt(repo, task, path, message, live, true)? {
            return Ok(shown);
        }
    }
    stop(format!("{} kept changing. Run the same `done` again.", repo.main))
}

/// Live files and all others land in two lines, so quick work on content never waits for a long check of code.
fn lines<'a>(repo: &Repo, files: impl IntoIterator<Item = &'a String>) -> BTreeSet<&'static str> {
    let direct = repo.config().direct.clone();
    files
        .into_iter()
        .map(|name| {
            let live = direct.iter().any(|folder| format!("{name}/").starts_with(&format!("{}/", folder.trim_end_matches('/'))));
            if live {
                "landing-live"
            } else {
                "landing"
            }
        })
        .collect()
}

fn in_line(repo: &Repo, task: &Value, path: &Path, live: &[String]) -> Result<Vec<Lock>> {
    let began = origin(repo.caller, task, path, &repo.main)?;
    let files = names(repo.caller, &["diff", "--name-only", &began, "HEAD"], path)?;
    lines(repo, files.iter().chain(live)).into_iter().map(|name| repo.lock(name, "", Some(task))).collect()
}

/// Whether what main got since that check cannot matter here: other files, none that decide how work is checked, and either
/// after a check that all others waited for, or only from the other line. The daily check sees those together.
pub fn still_checked(repo: &Repo, path: &Path, checked: &Value, base: &str, files: &[String], now: &Value) -> Result<bool> {
    if checked.is_null() || &checked[3] != now {
        return Ok(false);
    }
    let old = checked[0].as_str().unwrap_or("");
    let since = names(repo.caller, &["diff", "--name-only", old, base], path)?;
    if since.iter().any(|name| files.contains(name)) || rules_changed(repo, old, base, &since)? {
        return Ok(false);
    }
    let others = since.iter().filter(|name| *name != CONFIG);
    Ok(checked[2] == true || lines(repo, others).is_disjoint(&lines(repo, files)))
}

pub(super) fn look_again(repo: &Repo, task: &Value, live: bool) -> Result<()> {
    let folder = repo.main_folder()?;
    if live && folder != repo.checkout() {
        let checkout = repo.checkout().unwrap_or_default();
        return stop(format!(
            "{0} has another branch open now, but this task's live files are there. The user must go back to {1} first: agent task ask {2} \"Please check out {1} again in {0}.\" --only files",
            text(&checkout),
            repo.main,
            called(task)
        ));
    }
    repo.set_checkout(folder);
    Ok(())
}

pub fn changed_files(repo: &Repo, path: &Path, base: &str) -> Result<Vec<String>> {
    let caller = repo.caller;
    let files = names(caller, &["diff", "--name-only", base, "HEAD"], path)?;
    let mut both = Vec::new();
    for name in marked(path, &files) {
        if !decode(&git_fine(caller, &["show", &format!("{base}:{name}")], path)?.stdout).contains("<<<<<<< ") {
            both.push(name);
        }
    }
    if !both.is_empty() {
        return stop(format!("Still both versions of a conflict in: {}. Edit them into one, then run `done` again.", both.join(", ")));
    }
    let config = path.join(CONFIG);
    if files.iter().any(|name| name == CONFIG) && config.is_file() {
        parse_config(&fs::read_to_string(config)?)?;
    }
    Ok(files)
}

/// The proof's result, or None when main moved meanwhile.
fn attempt(repo: &Repo, task: &mut Value, path: &Path, message: &str, live: &[String], locked: bool) -> Result<Option<Value>> {
    let caller = repo.caller;
    look_again(repo, task, !live.is_empty())?;
    let settings = repo.settings()?; // What landed since may have changed them.
    repo.set_config(settings);
    let base = git(caller, &["rev-parse", &repo.main], path)?;
    let checked = task.get("checked_on").cloned().unwrap_or(Value::Null);
    bring_in_main(repo, task, path, &base)?;
    let files = changed_files(repo, path, &base)?;
    if files.is_empty() && live.is_empty() {
        if !landed(repo, task, Some(last_start(task)))?.is_empty() {
            // An earlier `done` was cut off after landing.
            return Ok(Some(task.get("after").cloned().unwrap_or(Value::Null)));
        }
        if !task.is("proof") && !task.is("by_people") && flow(task).result != "words" && !task.is("unchanged") {
            return stop(format!(
                "Nothing changed in {}. Did you edit somewhere else? Make the change there, and undo the other one if it was surely yours.\nAlready fine without changes? Show it: agent task proof {} \"COMMAND\", then `done` again.",
                text(&path),
                called(task)
            ));
        }
    }
    no_link_on_the_way(repo, path, live)?;
    wait_for_people(repo, task, message, live, &files, false)?;
    let tried = with_live_files(repo, path, live, || {
        let mixed = leave_out_earlier(repo, task, path, live)?;
        let now = blobs(caller, path, live)?;
        let as_now = Value::Object(now.clone());
        let all: Vec<String> = files.iter().chain(live).cloned().collect();
        let shown = if locked && still_checked(repo, path, &checked, &base, &all, &as_now)? {
            let text = format!("{} got other commits during the check. They touch none of these files, and were not checked together.", repo.main);
            remark(repo, task, &text, true)?;
            checked[1].clone()
        } else {
            let shown = verify(repo, task, path, &all, &base)?;
            task["checked_on"] = json!([base, shown, locked, as_now]);
            shown
        };
        Ok((mixed, now, shown))
    });
    let (mixed, now, shown) = match tried {
        Err(Error::Later(why)) => {
            wait_for_repair(repo, &why.task, &why.fault, &why.text)?;
            return Err(Error::Later(why));
        }
        other => other?,
    };
    let _held = if locked { Vec::new() } else { in_line(repo, task, path, live)? };
    let _main = repo.lock("main", "", Some(task))?;
    Ok(move_main(repo, task, path, message, &base, &files, &now, &mixed)?.then_some(shown))
}

/// What the judge already saw and accepted. It is not run once more for that, as the project's check covers what others changed.
/// Python's `task.get("passed") and task["proof"] and task.get("after")`: the `after`, when all three are there.
pub fn judged(task: &Value) -> Option<&Value> {
    (task.is("passed") && task.is("proof") && task.is("after")).then(|| &task["after"])
}

fn verify(repo: &Repo, task: &Value, path: &Path, files: &[String], base: &str) -> Result<Value> {
    let caller = repo.caller;
    let before: BTreeSet<String> = dirty(caller, path, &[])?.into_iter().collect();
    let broken = match if files.is_empty() { Ok(None) } else { check(repo, task, files, path, base, &mut Vec::new()) } {
        Err(Error::Later(why)) => {
            // The next `done` would take what the check rewrote for the worker's.
            set_apart(repo, task, path, &rewritten(caller, path, &before)?)?;
            return Err(Error::Later(why));
        }
        found => found?,
    };
    if let Some(broken) = broken.filter(|broken| !broken.is_empty()) {
        if let Some(text) = broken.strip_prefix(DOUBT) {
            return Err(Error::Later(Box::new(Later { task: task.clone(), fault: DOUBT.into(), text: text.into() })));
        }
        let checking = checking_files(repo, files)?;
        let ours = checking.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
        let hint = if ours.is_empty() {
            String::new()
        } else {
            format!("\nDid your change to {ours} make the check look at more? Only then a problem there can be older than your change. Fix it too. Too many? Let the check skip exactly the older ones, which is no loosening, and add them as a task: agent task add \"Fix ...\"")
        };
        return stop(format!("The change breaks something that works on {}:\n{broken}{hint}\nFix it, then run the same `done` again.", repo.main));
    }
    if task.is("group") {
        not_rewritten(repo, task, path, &before)?;
        return crate::group::hand_in::proofs(repo, task, path, &before);
    }
    if !task.is("proof") {
        not_rewritten(repo, task, path, &before)?;
        return Ok(Value::Null);
    }
    let shown = match judged(task) {
        Some(shown) => shown.clone(),
        None => {
            let shown = take_proof(repo, task, path, "after", true, 0.0)?;
            // The builder asks no one: its stop would send the work back.
            if shown.int("code") == 0 && !files.is_empty() && task.str("state") != "building" {
                if let Some(said) = same_pictures(repo, task, &shown)? {
                    return stop(said);
                }
            }
            shown
        }
    };
    let unsaved: Vec<String> = before.iter().cloned().collect();
    let state = fingerprint(caller, path, &unsaved)?;
    let code = shown.int("code");
    repo.change(|book| {
        let own = find_mut(book, task.id())?;
        own["shaky"] = (own.is("shaky") || code == 0 && own.str("proof_failed") == state).into();
        own["proof_failed"] = if code != 0 { state.clone() } else { String::new() }.into();
        Ok(())
    })?;
    if code != 0 {
        let mut moved = String::new();
        let wrote = rewritten(caller, path, &before)?;
        if !wrote.is_empty() {
            let shown: Vec<&str> = wrote.iter().take(20).map(String::as_str).collect();
            moved = format!("\nThese changed meanwhile, and were put back: {}. The new versions are in {}", shown.join(", "), set_apart(repo, task, path, &wrote)?.display());
        }
        return stop(format!(
            "The proof fails (exit {code}): {}\n{}{moved}{}\nKeep working. The user wants something else since that proof was written? agent task proof {3} \"NEW COMMAND\"   Cannot solve it? agent task stuck {3} \"WHY\"",
            task.str("proof"),
            shown.str("text"),
            tell_made(repo, task)?,
            called(task)
        ));
    }
    not_rewritten(repo, task, path, &before)?;
    Ok(shown)
}

/// A check may rewrite files, such as a lock file. The worker decides once whether that belongs to the work.
fn not_rewritten(repo: &Repo, task: &Value, path: &Path, before: &BTreeSet<String>) -> Result<()> {
    let caller = repo.caller;
    let written = rewritten(caller, path, before)?;
    if written.is_empty() {
        return Ok(());
    }
    let (again, new) = repo.change(|book| {
        let current = find_mut(book, task.id())?;
        let mut known: Vec<String> = current.strs("rewrote").into_iter().map(String::from).collect();
        // One that belongs to the work may have to change again. Ask that once, as some differ on every run.
        let began = origin(caller, task, path, &repo.main)?;
        let again: Vec<String> = names(caller, &["diff", "--name-only", &began, "HEAD"], path)?
            .into_iter()
            .filter(|name| written.contains(name) && known.iter().filter(|each| *each == name).count() == 1)
            .collect();
        let new: BTreeSet<String> = written.iter().filter(|name| !known.contains(name)).cloned().collect();
        known.extend(again.iter().cloned());
        known.extend(new.iter().cloned());
        current["rewrote"] = known.into();
        Ok((!again.is_empty(), !new.is_empty()))
    })?;
    let folder = set_apart(repo, task, path, &written)?;
    let modules = submodules(caller, path)?;
    if again || new {
        let patched: String = written
            .iter()
            .filter(|name| modules.contains(name))
            .map(|name| {
                let patch = folder.join(named(&format!("{name}.patch")));
                format!("For the submodule {name}: {} apply {}, then commit and push it there. ", git_in(&path.join(named(name))), quote(&text(&patch)))
            })
            .collect();
        let shown: Vec<&str> = written.iter().take(20).map(String::as_str).collect();
        return stop(format!(
            "These changed while the check ran, by it or by you: {}. The new versions are in {}, and your copy is as before.\nDo they belong to the work (a lock file, for example)? Then move them back to {} and run {} add FILE. {patched}Either way, run the same `done` again.{}",
            shown.join(", "),
            text(&folder),
            text(&path),
            git_in(path),
            tell_made(repo, task)?
        ));
    }
    Ok(())
}

/// What the user said since the worker last looked, once.
pub fn heard(repo: &Repo, task: &Value) -> Result<String> {
    let new = repo.change(|book| {
        let current = find_mut(book, task.id())?;
        let read = current.int("read") as usize;
        let words = current.strs("words");
        let count = words.len();
        let new: Vec<String> = strings(words.get(read..).unwrap_or_default());
        current["read"] = count.into();
        if new.is_empty() {
            current["done_for"] = count.into(); // Whatever comes after these words is still to do.
        }
        Ok(new)
    })?;
    Ok(if new.is_empty() { String::new() } else { format!("The user has said more since you began:\n  {}\nDo that too, or instead, then run `done` again.", new.join("\n  ")) })
}

/// `time.sleep`, which a signal to stop ends.
fn pause(milliseconds: i32) -> Result<()> {
    let mut signal = libc::pollfd { fd: crate::signal_fd(), events: libc::POLLIN, revents: 0 };
    unsafe { libc::poll(&mut signal, 1, milliseconds) };
    crate::stopped()
}

/// The files that are unsaved in the main checkout, but already exactly what this task makes of them. Nothing else may be in the way.
pub(super) fn wait_for_people(repo: &Repo, task: &Value, message: &str, live: &[String], files: &[String], moving: bool) -> Result<Vec<String>> {
    let caller = repo.caller;
    let path = repo.slot(task.text("slot"));
    let mut same: Vec<String> = Vec::new();
    let (mut waits, mut busy) = (Vec::new(), String::new());
    for _ in 0..20 {
        // Another git command usually needs only a moment.
        (waits, busy) = in_the_way(repo, files)?;
        if let (false, Some(checkout)) = (waits.is_empty(), repo.checkout()) {
            let here = blobs(caller, &checkout, &waits)?;
            same.clear();
            for name in &waits {
                let handed = task.get("handed").and_then(|handed| handed.get(name)).is_some();
                if handed || here.get(name) == Some(&json!(saved(caller, &path, name)?)) {
                    same.push(name.clone());
                }
            }
            waits.retain(|name| !same.contains(name));
        }
        if !waits.is_empty() || !busy.starts_with("git is busy") {
            break;
        }
        pause(250)?;
    }
    if !waits.is_empty() || !busy.is_empty() {
        if !moving {
            // Maybe it is another task that is landing right now.
            let _main = repo.lock("main", "", Some(task))?;
            return wait_for_people(repo, task, message, live, files, true);
        }
        hold(repo, task, message, live, &waits, &busy)?;
    }
    Ok(same)
}

/// [mode, object] of a file in the copy's last commit, like `blobs`.
pub fn saved(caller: &Caller, path: &Path, name: &str) -> Result<[String; 2]> {
    let line = git(caller, &["ls-tree", "HEAD", "--", name], path)?;
    let mut words = line.split_whitespace();
    Ok(match (words.next(), words.nth(1)) {
        (Some(mode), Some(object)) => [mode.to_string(), object.to_string()],
        _ => [String::new(), String::new()],
    })
}

/// Keep finished work until people have saved theirs. It continues by itself after that.
fn hold(repo: &Repo, task: &Value, message: &str, live: &[String], waits: &[String], why: &str) -> Result<()> {
    let checkout = repo.checkout().unwrap_or_default();
    let reason = if waits.is_empty() {
        format!("{} is not ready: {why}", text(&checkout))
    } else {
        format!("{} has unsaved edits in: {}", text(&checkout), waits.iter().take(10).cloned().collect::<Vec<_>>().join(", "))
    };
    repo.change(|book| {
        event(book, "main has edits", json!({"task": task.id()}));
        put_back(repo, book, task, "held", None, json!({"finished": message, "files": live, "waits": waits, "reason": reason}))
    })?;
    stop(format!("{reason}\nThat is someone else's work: do not touch it. Yours is finished and kept, and lands when that is committed or put back. Report and stop."))
}
