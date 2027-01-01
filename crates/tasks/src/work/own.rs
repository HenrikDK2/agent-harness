//! `own`: the manager gives a task live files exactly as they stand, whoever wrote what is in them.

use serde_json::{json, Value};
use std::fs;
use std::path::Component;

use super::landing::{blobs, called, live_edits};
use super::repo::{event, find, find_mut, path as named, quote, short, Fields, Repo};
use super::{stop, Args, Result};

/// A file that is gone has no object.
const GONE: &str = "deleted";

/// [object, name] of each line, as `git hash-object` names objects.
fn listed(text: &str) -> Result<Vec<(String, String)>> {
    let mut found: Vec<(String, String)> = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let Some((object, name)) = line.split_once(' ').map(|(object, name)| (object, name.trim())) else {
            return stop(format!("Not `OBJECT PATH`: {}", short(line, 200)));
        };
        if object != GONE && !(matches!(object.len(), 40 | 64) && object.bytes().all(|each| each.is_ascii_hexdigit())) {
            return stop(format!("Not an object: {}. Each line is `OBJECT PATH`, the object from: git hash-object PATH. A deleted file: `{GONE} PATH`", short(object, 80)));
        }
        if name.is_empty() || !named(name).components().all(|part| matches!(part, Component::Normal(_))) {
            return stop(format!("Paths begin at the top of the repository: {}", short(line, 200)));
        }
        if found.iter().any(|(_, each)| each == name) {
            return stop(format!("Listed twice: {name}"));
        }
        found.push((object.to_lowercase(), name.into()));
    }
    if found.is_empty() {
        return stop("The list is empty.");
    }
    Ok(found)
}

/// Whether a task handed this file in, or was given it.
fn holds(task: &Value, name: &str) -> bool {
    task.strs("files").contains(&name) || ["handed", "claimed"].iter().any(|key| task.get(key).and_then(|files| files.get(name)).is_some())
}

/// Whether the file changed while this task runs. By whom, nobody noted.
fn beside(task: &Value, name: &str, now: &Value) -> bool {
    task.str("state") == "running" && task.get("live_now").and_then(|live| live.get(name)) != Some(now)
}

pub fn own(repo: &Repo, args: &Args) -> Result<()> {
    if repo.worker_slot().is_some() {
        return stop("Only the manager says whose live files are.");
    }
    let Some(checkout) = repo.checkout() else {
        return stop(format!("{} is not checked out anywhere, so there are no live files.", repo.main));
    };
    let [list] = &args.files[..] else { return stop("One file with the list.") };
    let list = listed(&fs::read_to_string(repo.caller.path(list)).map_err(|why| super::Error::Stop(format!("{list}: {why}")))?)?;
    let names: Vec<String> = list.iter().map(|(_, name)| name.clone()).collect();
    let edits = live_edits(repo)?;
    let there = blobs(repo.caller, &checkout, &names)?;
    let mut wrong = Vec::new();
    for (object, name) in &list {
        let now = there[name][1].as_str().unwrap_or("");
        if now != if object == GONE { "" } else { object } {
            wrong.push(format!("{} is not as listed, but {}", quote(name), if now.is_empty() { GONE } else { now }));
        } else if !edits.contains_key(name) {
            wrong.push(format!("{} is no unsaved edit in a `direct` folder", quote(name)));
        }
    }
    if !wrong.is_empty() {
        return stop(format!("Nothing was given. Look at each, then write the list anew:\n  {}", wrong.iter().take(40).cloned().collect::<Vec<_>>().join("\n  ")));
    }
    let (id, whose, running, moved) = repo.change(|book| {
        let task = find(book, &args.id)?;
        let id = task.id();
        if !["open", "running"].contains(&task.str("state")) || crate::wrap::away::is_away(task) {
            return stop(format!("Task {id} is {}. Live files are given to one that is open or running here.", task.str("state")));
        }
        let with = args.with.iter().map(|each| Ok(find(book, each)?.id())).collect::<Result<Vec<_>>>()?;
        let others: Vec<&Value> = book.list("tasks").iter().filter(|each| each.id() != id && !["accepted", "dropped"].contains(&each.str("state"))).collect();
        let held: Vec<(i64, String, Vec<&str>)> = others
            .iter()
            .map(|each| (each.id(), each.text("state"), names.iter().filter(|name| holds(each, name)).map(String::as_str).collect::<Vec<_>>()))
            .filter(|(_, _, files)| !files.is_empty())
            .collect();
        let unsaid: Vec<String> = held.iter().filter(|(other, ..)| !with.contains(other)).map(|(other, state, files)| format!("{other} ({state}): {}", short(&files.join(", "), 300))).collect();
        if !unsaid.is_empty() {
            let all: Vec<String> = held.iter().map(|(other, ..)| other.to_string()).collect();
            return stop(format!(
                "Nothing was given. These unfinished tasks handed in work in the same files, and what is left of it would land with task {id}:\n  {}\nShall it? Add: --with {}",
                unsaid.join("\n  "),
                all.join(" ")
            ));
        }
        let running: Vec<String> = others.iter().filter(|each| names.iter().any(|name| beside(each, name, &there[name]))).map(|each| each.id().to_string()).collect();
        let whose: Vec<i64> = held.iter().map(|(other, ..)| *other).collect();
        // A file has one owner. What else the others were given stays theirs.
        let mut moved = Vec::new();
        for &other in &whose {
            let before = find_mut(book, other)?;
            let Some(claimed) = before.get_mut("claimed").and_then(Value::as_object_mut) else { continue };
            let had = claimed.len();
            claimed.retain(|name, _| !names.contains(name));
            if claimed.len() < had {
                moved.push(format!("{} from task {other}, which keeps {}", had - claimed.len(), claimed.len()));
            }
        }
        let task = find_mut(book, id)?;
        if task.get("live").is_none() {
            task["live"] = edits.clone().into();
        }
        for key in ["live_now", "claimed"] {
            if task.get(key).and_then(Value::as_object).is_none() {
                task[key] = json!({});
            }
        }
        for (name, now) in &there {
            // As if it had been like main when the task began: then all that is in it is the task's.
            if let Some(live) = task["live"].as_object_mut() {
                live.shift_remove(name);
            }
            task["live_now"][name] = now.clone();
            task["claimed"][name] = now.clone();
        }
        let mut with: Vec<Value> = task.list("claimed_with").to_vec();
        with.extend(whose.iter().map(|other| json!(other)).filter(|other| !task.list("claimed_with").contains(other)));
        task["claimed_with"] = with.into();
        event(book, "own", json!({"task": id, "files": names.len(), "with": whose}));
        Ok((id, whose, running, moved))
    })?;
    let with: Vec<String> = whose.iter().map(i64::to_string).collect();
    let with = if with.is_empty() { String::new() } else { format!(", with what tasks {} may have left in them", with.join(", ")) };
    repo.caller.say(format!(
        "Task {id} owns these {} live files as they stand{with}. Its next `done` takes them all by itself: agent task done {id} \"WHAT CHANGED\"\nOne that changes before its worker starts is refused, and then you list it again.",
        names.len()
    ));
    if !moved.is_empty() {
        repo.caller.say(format!("Taken over: {}.", moved.join("; ")));
    }
    if !running.is_empty() {
        repo.caller.say(format!("Some changed while tasks {} ran, which did not hand them in. By one of them? Then tell its worker.", running.join(", ")));
    }
    Ok(())
}

/// What `done` takes without being told. A file that is no longer as it was given is taken only from the worker who
/// changed it in this try and names it.
pub fn given(repo: &Repo, task: &Value, said: &[String]) -> Result<Vec<String>> {
    let (Some(claimed), Some(checkout)) = (task.get("claimed").and_then(Value::as_object).filter(|claimed| !claimed.is_empty()), repo.checkout()) else {
        return Ok(Vec::new());
    };
    let names: Vec<String> = claimed.keys().cloned().collect();
    let now = blobs(repo.caller, &checkout, &names)?;
    let spoken = |name: &String| said.iter().any(|each| named(each).ends_with(named(name)));
    let (own, strange): (Vec<&String>, Vec<&String>) = names
        .iter()
        .filter(|name| now.get(*name) != claimed.get(*name))
        .partition(|name| task.get("live_now").and_then(|live| live.get(*name)) == claimed.get(*name));
    if !strange.is_empty() {
        return stop(format!(
            "These changed after the manager gave them to this task and before you began, so they are not taken: {}\nagent task ask {} \"They changed since. List them again?\"",
            short(&strange.iter().map(|name| quote(name)).collect::<Vec<_>>().join(", "), 2000),
            called(task)
        ));
    }
    let silent: Vec<String> = own.into_iter().filter(|name| !spoken(name)).map(|name| quote(name)).collect();
    if !silent.is_empty() {
        return stop(format!(
            "These changed since you began:\n  {}\nAll by you? Name them behind the message. Someone else? agent task ask {} \"...\"",
            silent.join("\n  "),
            called(task)
        ));
    }
    Ok(names.into_iter().filter(|name| !spoken(name)).map(|name| checkout.join(named(&name)).to_string_lossy().into_owned()).collect())
}
