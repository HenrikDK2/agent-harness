//! Pause, finishing first, drop and resume.

use serde_json::{json, Value};
use std::fs;
use std::os::fd::AsRawFd;
use std::time::Duration;

use super::builder::start_builder;
use super::checks::{stop_orphan, stop_running};
use super::copies::release;
use super::landing::{landed, live_edits, unnamed};
use super::repo::{event, find, find_mut, git_file, me, mends_main, words_from, Fields, Repo};
use super::{stop, Args, Result};
use super::read::{finished, joined, tasks, holds};
use super::open::{pidfd, wait_for};
use super::done::{landed_unseen, still_unsaved};
use super::add::planned;
use super::start::awaited;

pub fn drop(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let words = words_from(caller, args.text())?;
    if args.kept {
        if repo.worker_slot().is_some() {
            return stop("Only the manager decides what a closed task leaves.");
        }
        return crate::kept::delete(repo, &args.id);
    }
    let (alone, parts) = repo.change(|book| {
        let key = find(book, &args.id)?.id();
        let worker = repo.worker_slot().is_some();
        if worker && !planned(repo, book, find(book, key)?) {
            return stop("Only the user drops a task. Use `stuck` or `ask`.");
        }
        let mut parts = if find(book, key)?.is("group") || find(book, key)?.is("grouped") { Vec::new() } else { only_for(book, key)? };
        // A plan's worker takes back only what its plan added.
        if worker {
            parts.retain(|&part| find(book, part).is_ok_and(|part| planned(repo, book, part)));
        }
        let mut alone = Vec::new(); // Others may be in the same check.
        for &each in [key].iter().chain(&parts) {
            if find(book, each)?.str("state") != "queued" {
                alone.push(each);
            }
        }
        Ok((alone, parts))
    })?;
    for each in alone {
        stop_running(repo, each);
    }
    let mut elsewhere = Vec::new();
    let (id, earlier, live, left, group) = repo.change(|book| {
        for &each in [find(book, &args.id)?.id()].iter().chain(&parts) {
            let task = find_mut(book, each)?;
            if crate::wrap::away::is_away(task) {
                elsewhere.push(crate::wrap::away::cannot_stop(task));
                crate::wrap::away::forget(task);
            }
        }
        let key = find(book, &args.id)?.id();
        if let Some(group) = find(book, key)?["grouped"].as_i64() {
            crate::group::member_update(book, group, &format!("Task {key} was dropped. Leave its work out of the hand-in."), &[])?;
            crate::group::remove(book, key)?;
        }
        let task = find_mut(book, key)?;
        if crate::group::is_group(task) {
            release(repo, task)?;
            crate::group::dissolve(book, key, &words)?;
            return Ok((key, String::new(), Vec::new(), Vec::new(), true));
        }
        if !task.is("landed") {
            task["landed"] = json!(landed(repo, task, None)?);
        }
        let live = if task.str("state") == "running" {
            unnamed(repo, task, &[])?
        } else {
            let files = task.strs("files");
            live_edits(repo)?.keys().filter(|name| files.contains(&name.as_str())).cloned().collect()
        };
        release(repo, task)?;
        let _ = std::fs::remove_dir_all(repo.scratch(format!("kept-{}", task.id())));
        task["state"] = "dropped".into();
        task["dropped"] = words.as_str().into();
        let (id, earlier) = (task.id(), task.strs("landed").iter().rev().copied().collect::<Vec<_>>().join(" "));
        for &each in &parts {
            let part = find_mut(book, each)?;
            release(repo, part)?;
            let _ = std::fs::remove_dir_all(repo.scratch(format!("kept-{each}")));
            part["state"] = "dropped".into();
            part["dropped"] = words.as_str().into();
        }
        let left: Vec<i64> = tasks(book).iter().filter(|each| each.get("planned_by").and_then(Value::as_i64) == Some(id) && each.str("state") == "open").map(|each| each.id()).collect();
        Ok((id, earlier, live, left, false))
    })?;
    start_builder(repo)?; // It stopped if it was busy with this one.
    if !live.is_empty() {
        caller.say(still_unsaved(repo, &live));
    }
    if group {
        caller.say(format!("Dissolved group {id}. If a worker had it, stop that worker."));
    } else {
        caller.say(format!("Dropped task {id}. If a worker had it, stop that worker."));
    }
    for line in &elsewhere {
        caller.say(line);
    }
    if !parts.is_empty() {
        caller.say(format!("Dropped its parts too: {}. Stop their workers as well.", joined(&parts)));
    }
    if !left.is_empty() && repo.worker_slot().is_none() {
        let commands: Vec<String> = left.iter().map(|each| format!("agent task drop {each} \"its plan was dropped\"")).collect();
        caller.say(format!(
            "It was a plan, and these tasks it added are still open: {}. They no longer wait for it. Unwanted too? {}",
            joined(&left),
            commands.join(" && ")
        ));
    }
    if !earlier.is_empty() {
        caller.say(format!("Its earlier work is still on {}. Unwanted too? agent task add \"Undo {earlier}\" --as rework", repo.main));
    }
    Ok(())
}

/// The unfinished parts that only this task needs, and their parts.
fn only_for(book: &Value, whole: i64) -> Result<Vec<i64>> {
    let mut gone = vec![whole];
    let mut at = 0;
    while at < gone.len() {
        for part in find(book, gone[at])?.list("needs") {
            let part = find(book, part.as_i64().unwrap_or_default())?;
            let id = part.id();
            let needed = tasks(book).iter().any(|each| !gone.contains(&each.id()) && !finished(each) && holds(each, "needs", id));
            if !gone.contains(&id) && !needed && !part.is("fault") && !matches!(part.str("state"), "judging" | "accepted" | "dropped") {
                gone.push(id);
            }
        }
        at += 1;
    }
    Ok(gone.split_off(1))
}

/// Under `pause --finish` only what was begun goes on, under `--these` only what was named, with the parts it needs and the repair of main.
pub(crate) fn not_begun(book: &Value, task: &Value) -> bool {
    fn held(book: &Value, id: i64) -> bool {
        holds(&book["finish"], "tasks", id) || tasks(book).iter().any(|each| !finished(each) && holds(each, "needs", id) && held(book, each.id()))
    }
    book.is("finish") && !held(book, task.id())
        && !(task.is("group") && crate::group::members(task).iter().all(|&id| held(book, id)))
        && !mends_main(book, task)
}

/// What still has to come to its end before all that `--finish` holds for is done.
pub(crate) fn left(book: &Value) -> Vec<i64> {
    let mut left: Vec<i64> = tasks(book).iter().filter(|task| !finished(task) && !matches!(task.str("state"), "held" | "grouped") && !not_begun(book, task)).map(|task| task.id()).collect();
    left.sort_unstable(); // The list's order changes as tasks are put first.
    left
}

/// `pause --finish`: nothing is stopped. The list notes what was begun, and nothing else starts. `--these`: it notes only the
/// named ones and what is at work at this moment, also in place of an earlier order.
fn finish_first(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let words = words_from(caller, args.text())?;
    let (lifted, left) = repo.change(|book| {
        if book.str("paused").contains("init --main") {
            return stop(format!("Nothing starts already. It waits for this: {}", book.str("paused")));
        }
        let mut held = if args.these { Vec::new() } else { book["finish"]["tasks"].as_array().cloned().unwrap_or_default() };
        let mut add = |id: i64| {
            if !held.contains(&id.into()) {
                held.push(id.into());
            }
        };
        for id in &args.ids {
            add(find(book, id)?.id());
        }
        let lifted = book.is("paused");
        if args.these || !book.is("finish") {
            for task in tasks(book) {
                // One that was sent back, went silent or was paused is begun too: its work is there and nobody is at it.
                if matches!(task.str("state"), "running" | "queued" | "building" | "judging" | "asking") && !(args.these && task.str("state") == "asking") || !args.these && matches!(task.str("state"), "open" | "grouped") && (crate::steps::started(book, task) || awaited(repo, task)) {
                    add(task.id());
                }
            }
        }
        let first = if book.is("finish") && !args.these { book["finish"]["words"].clone() } else { words.as_str().into() };
        book["finish"] = json!({"words": first, "tasks": held, "these": args.these || book["finish"].is("these")});
        if args.these {
            crate::group::respect_finish(book)?;
        }
        book["paused"] = "".into();
        book["stopped"] = json!([]);
        event(book, "finish", json!({"words": words}));
        Ok((lifted, left(book)))
    })?;
    if lifted {
        let _ = fs::remove_file(repo.slots.join("paused"));
        start_builder(repo)?;
    }
    let lifted = if lifted { "The full pause is lifted. " } else { "" };
    let these = if left.is_empty() { "Nothing begun is left".to_string() } else { format!("Only {} on, to its end: {}", if args.these { "this goes" } else { "what was begun goes" }, joined(&left)) };
    caller.say(format!("{lifted}{these}. Nothing was stopped, and nothing else starts. All again, on the user's word: agent task resume\nNow run: agent task"));
    Ok(())
}

pub fn pause(repo: &Repo, args: &Args) -> Result<()> {
    if args.these && args.ids.is_empty() {
        return stop("Which ones? agent task pause \"THEIR WORDS\" --these ID...");
    }
    if args.finish || args.these {
        return finish_first(repo, args);
    }
    let caller = repo.caller;
    if !args.ids.is_empty() {
        return stop("Task IDs go only with --finish: agent task pause \"THEIR WORDS\" --finish ID");
    }
    let words = words_from(caller, args.text());
    let (keys, spare, working) = repo.change(|book| {
        if book.str("paused").contains("init --main") {
            return stop(format!("Nothing starts already. It waits for this: {}", book.str("paused")));
        }
        book["paused"] = words?.into();
        let running: Vec<&Value> = tasks(book).iter().filter(|task| task.str("state") == "running").collect();
        // The guard ends these at their next step.
        let stopped: Vec<Value> = running.iter().filter_map(|task| task.list("tries").last()).map(|last| last["who"].clone()).collect();
        let working = !stopped.is_empty();
        let mut keys: Vec<i64> = tasks(book).iter().filter(|task| matches!(task.str("state"), "queued" | "building")).map(|task| task.id()).collect();
        keys.extend(running.iter().map(|task| task.id()));
        let mut spare: Vec<String> = book.get("manager").and_then(Value::as_str).map(str::to_string).into_iter().collect();
        spare.push(me(caller, book));
        book["stopped"] = stopped.into();
        Ok((keys, spare, working))
    })?;
    fs::create_dir_all(&repo.slots)?;
    fs::File::options().create(true).append(true).open(repo.slots.join("paused"))?; // The hooks look for this before they look at anything else.
    stop_rooms(repo, &spare)?;
    // The builder stops at once too, and so do the proofs. What it was checking keeps its place, and is checked after the pause.
    for key in keys {
        stop_running(repo, key);
        for note in logs(repo, &format!("running-{key}-")) {
            stop_orphan(&note);
        }
    }
    let mut elsewhere = Vec::new();
    repo.change(|book| {
        let running: Vec<i64> = tasks(book).iter().filter(|task| task.str("state") == "running").map(|task| task.id()).collect();
        for id in running {
            if landed_unseen(repo, book, id)? {
                continue;
            }
            let task = find_mut(book, id)?;
            if task.is("slot") {
                let slot = repo.slot(task.text("slot"));
                if slot.join(".git").exists() {
                    let _ = fs::remove_file(git_file(caller, &slot, "index.lock")?); // Its owner was just stopped.
                }
            }
            release(repo, task)?;
            if crate::wrap::away::is_away(task) {
                elsewhere.push(crate::wrap::away::cannot_stop(task));
                crate::wrap::away::forget(task);
            }
            if let Some(last) = task.list_mut("tries").last_mut() {
                last["ended"] = "paused".into();
            }
            task["state"] = "open".into();
            task["sent"] = 0.into();
        }
        Ok(())
    })?;
    caller.say("Paused. The builder, the proofs and the commands of workers are stopped, and nothing new starts. Their tasks are open again with all work kept. A worker ends at its next step, where its app runs the guard. Later: agent task resume");
    for line in &elsewhere {
        caller.say(line);
    }
    if working {
        caller.say("Meant to let them finish? agent task pause \"WORDS\" --finish");
    }
    Ok(())
}

/// The files in `logs` whose name begins so.
fn logs(repo: &Repo, start: &str) -> Vec<std::path::PathBuf> {
    let Ok(found) = fs::read_dir(repo.home.join("logs")) else { return Vec::new() };
    found.flatten().filter(|each| each.file_name().to_string_lossy().starts_with(start)).map(|each| each.path()).collect()
}

/// When the process with this number began, as the kernel counts it.
fn born(pid: i32) -> Option<String> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    text.rsplit_once(')')?.1.split_whitespace().nth(19).map(str::to_string)
}

/// End each command that runs in a room of this project, but those of the manager, and wait until it is gone.
pub fn stop_rooms(repo: &Repo, spare: &[String]) -> Result<()> {
    let asking = repo.caller.var("AGENT_ROOM_PID");
    let mut ending = Vec::new();
    for note in logs(repo, "room-") {
        let Some(pid) = note.file_name().and_then(|name| name.to_str()?.get(5..)?.parse::<i32>().ok()) else { continue };
        let Ok(text) = fs::read_to_string(&note) else { continue };
        let (when, who) = text.trim().split_once(' ').unwrap_or((text.trim(), ""));
        // Taken first, so that the number cannot go to another process in between.
        let end = pidfd(pid);
        let Some(there) = born(pid) else { continue };
        if there != when {
            let _ = fs::remove_file(&note);
        } else if pid.to_string() != asking && !spare.iter().any(|each| each == who) {
            unsafe { libc::kill(pid, libc::SIGTERM) };
            ending.extend(end);
        }
    }
    for end in ending {
        wait_for(&[end.as_raw_fd()], Duration::from_secs(15))?;
    }
    Ok(())
}

pub fn resume(repo: &Repo, args: &Args) -> Result<()> {
    let finishing = repo.change(|book| {
        if book.str("paused").contains("init --main") {
            return stop(format!("First: {}", book.str("paused")));
        }
        let finishing = book.is("finish");
        book["paused"] = "".into();
        book["stopped"] = json!([]);
        if let Some(book) = book.as_object_mut() {
            book.shift_remove("wrapup");
            book.shift_remove("finish");
        }
        Ok(finishing)
    })?;
    let _ = fs::remove_file(repo.slots.join("paused"));
    start_builder(repo)?;
    let too = if finishing { " The order to only finish is over too." } else { "" };
    repo.caller.say(format!("Resumed: all open tasks are offered again.{too} Now run: agent task"));
    Ok(())
}
