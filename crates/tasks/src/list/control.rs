//! Pause, drop and resume.

use serde_json::{json, Value};
use std::fs;
use std::os::fd::AsRawFd;
use std::time::Duration;

use super::builder::start_builder;
use super::checks::{stop_orphan, stop_running};
use super::copies::release;
use super::landing::{landed, live_edits, unnamed};
use super::repo::{find, find_mut, git_file, me, words_from, Fields, Repo};
use super::{stop, Args, Result};
use super::read::{finished, joined, tasks, holds};
use super::open::{pidfd, wait_for};
use super::done::{landed_unseen, still_unsaved};
use super::add::planned;

pub fn drop(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let words = words_from(caller, args.text())?;
    if args.kept {
        if repo.worker_slot().is_some() {
            return stop("Only the manager passes on that the user wants files gone.");
        }
        return crate::kept::delete(repo, &args.id);
    }
    let (alone, parts) = repo.change(|book| {
        let key = find(book, &args.id)?.id();
        let worker = repo.worker_slot().is_some();
        if worker && !planned(repo, book, find(book, key)?) {
            return stop("Only the user drops a task. Use `stuck` or `ask`.");
        }
        let mut parts = only_for(book, key)?;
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
    let (id, earlier, live, left) = repo.change(|book| {
        let task = find_mut(book, &args.id)?;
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
        Ok((id, earlier, live, left))
    })?;
    start_builder(repo)?; // It stopped if it was busy with this one.
    if !live.is_empty() {
        caller.say(still_unsaved(repo, &live));
    }
    caller.say(format!("Dropped task {id}. If a worker had it, stop that worker."));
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

pub fn pause(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let words = words_from(caller, args.text());
    let (keys, spare) = repo.change(|book| {
        if book.str("paused").contains("init --main") {
            return stop(format!("Nothing starts already. It waits for this: {}", book.str("paused")));
        }
        book["paused"] = words?.into();
        let running: Vec<&Value> = tasks(book).iter().filter(|task| task.str("state") == "running").collect();
        // The guard ends these at their next step.
        let stopped: Vec<Value> = running.iter().filter_map(|task| task.list("tries").last()).map(|last| last["who"].clone()).collect();
        let mut keys: Vec<i64> = tasks(book).iter().filter(|task| matches!(task.str("state"), "queued" | "building")).map(|task| task.id()).collect();
        keys.extend(running.iter().map(|task| task.id()));
        let mut spare: Vec<String> = book.get("manager").and_then(Value::as_str).map(str::to_string).into_iter().collect();
        spare.push(me(caller, book));
        book["stopped"] = stopped.into();
        Ok((keys, spare))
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
            if let Some(last) = task.list_mut("tries").last_mut() {
                last["ended"] = "paused".into();
            }
            task["state"] = "open".into();
            task["sent"] = 0.into();
        }
        Ok(())
    })?;
    caller.say("Paused. The builder, the proofs and the commands of workers are stopped, and nothing new starts. Their tasks are open again with all work kept. A worker ends at its next step, where its app runs the guard. Later: agent task resume");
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
    repo.change(|book| {
        if book.str("paused").contains("init --main") {
            return stop(format!("First: {}", book.str("paused")));
        }
        book["paused"] = "".into();
        book["stopped"] = json!([]);
        if let Some(book) = book.as_object_mut() {
            book.shift_remove("wrapup");
        }
        Ok(())
    })?;
    let _ = fs::remove_file(repo.slots.join("paused"));
    start_builder(repo)?;
    repo.caller.say("Resumed. Now run: agent task");
    Ok(())
}
