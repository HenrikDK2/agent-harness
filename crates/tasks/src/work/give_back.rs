//! `stuck` and `ask`: a worker gives its task back. A tool that is missing is made first.

use regex::Regex;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use super::checks::{keep_pictures, stop_orphan};
use super::copies::release;
use super::landing::unnamed;
use super::repo::{event, find, find_mut, me, new_task, now, words_from, Fields, Repo};
use super::problems::talked;
use super::read::holds;
use super::{outlive, stop, Args, Result};
use super::done::{landed_unseen, still_unsaved};
use super::climb;
use super::claim::{TOO_SOON, last_try, keep, set_last_try, not_yours};

pub fn stuck(repo: &Repo, args: &Args) -> Result<()> {
    if args.ended {
        ended(repo, args)
    } else {
        give_back(repo, args, "open")
    }
}

/// The manager frees a task whose worker is gone. That is not a failed try.
fn ended(repo: &Repo, args: &Args) -> Result<()> {
    let words = words_from(repo.caller, args.text())?;
    let mut elsewhere = String::new();
    let over = repo.change(|book| {
        let task = find(book, &args.id)?;
        let id = task.id();
        if crate::wrap::away::is_away(task) {
            elsewhere = format!("{}\n", crate::wrap::away::cannot_stop(task));
        }
        if task.str("state") != "running" || repo.worker_slot().is_some_and(|slot| slot != 0) {
            return stop(format!("Task {id} is {}. Only the manager frees a running task, and not from a worker's copy.", task.str("state")));
        }
        outlive::leave(repo, id)?;
        let begins = format!("running-{id}-");
        let notes: Vec<PathBuf> =
            fs::read_dir(repo.home.join("logs")).into_iter().flatten().flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with(&begins)).map(|entry| entry.path()).collect();
        for note in &notes {
            stop_orphan(note);
        }
        let alive = |note: &PathBuf| {
            fs::metadata(note).is_ok_and(|seen| {
                let changed = seen.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0.0, |since| since.as_secs_f64());
                seen.len() > 0 || now() - changed < 10.0
            })
        };
        if notes.iter().any(alive) {
            return stop(format!("Task {id} still runs a check or proof, so its worker is there."));
        }
        let over = landed_unseen(repo, book, id)?;
        if !over {
            let mut task = find(book, id)?.clone();
            // What they tried out goes to the next one, so it is put aside before the copy is freed.
            let kept = repo.scratch(format!("kept-{id}"));
            let _ = fs::remove_dir_all(&kept);
            let _ = fs::rename(repo.scratch(task.text("slot")), kept);
            release(repo, &mut task)?;
            set_last_try(&mut task, "ended", words.as_str().into());
            set_last_try(&mut task, "manager", words.as_str().into()); // Unlike `ended`, never the harness's own words.
            task["state"] = "open".into();
            task["sent"] = 0.into();
            crate::wrap::away::forget(&mut task);
            keep(book, &task)?;
            event(book, "silent", json!({"task": id}));
        }
        Ok(over)
    })?;
    let what = if over { format!("Its work is already on {} and waits for the judge.", repo.main) } else { "Freed. Its work is kept for the next worker.".into() };
    repo.caller.say(format!("{elsewhere}{what} Now run: agent task"));
    Ok(())
}

pub fn ask(repo: &Repo, args: &Args) -> Result<()> {
    if args.only == "wish" && repo.worker_slot().is_some_and(|slot| slot != 0) {
        return stop("The manager knows what the user wants. Ask without --only.");
    }
    give_back(repo, args, "asking")
}

/// How such words begin. A judge may name the stage before them.
const MISSING: &str = r"(?i)^\W*(\w+:\s*)?tool missing\b";

/// What a worker or a judge writes when the project's tools cannot make it well and cheaply.
pub(crate) fn tool_missing(words: &str) -> bool {
    Regex::new(MISSING).is_ok_and(|begins| begins.is_match(words))
}

/// Refuses it when it does not say what the tool must be able to do.
pub(crate) fn tool_described(words: &str) -> Result<()> {
    let rest = Regex::new(MISSING).map(|begins| begins.replace(words, "")).unwrap_or_default();
    if rest.split_whitespace().filter(|word| word.chars().any(char::is_alphanumeric)).count() < 3 {
        return stop("Say what the tool must do: \"TOOL MISSING: what it must be able to do, what was tried, what it cost\"");
    }
    Ok(())
}

/// Whether `task` waits for `other` as for a tool: one made for a missing tool, or one of the manager's that it needs a tool from.
pub(crate) fn tool_for(task: &Value, other: &Value) -> bool {
    let named = |text: &str| Regex::new(r"(?i)\btools?\b").is_ok_and(|tool| tool.is_match(text));
    other.get("asked_by").and_then(Value::as_i64).is_some() || holds(task, "behind", other.id()) && (named(task.str("uses")) || other.strs("words").iter().any(|words| named(words)))
}

/// The tool comes first, and then this goes on. That is no failed try. A tool that it waits for already hears of it.
pub(crate) fn tool_first(book: &mut Value, id: i64, words: &str) -> Result<()> {
    let task = find(book, id)?;
    let unfinished = |other: &Value| !matches!(other.str("state"), "accepted" | "dropped") && tool_for(task, other);
    let waited = task.list("needs").iter().chain(task.list("behind")).filter_map(Value::as_i64).find(|&each| find(book, each).is_ok_and(unfinished));
    let tool = match waited {
        Some(tool) => {
            find_mut(book, tool)?.list_mut("words").push(format!("Task {id} needs this of the tool too. {words}").into());
            tool
        }
        None => {
            let wish = format!("Task {id} cannot be made well with what the project has. Make the tool for it, or improve the closest one, so that it is good and cheap for all work of this sort. {words}");
            // The one before did not do, so this one begins a step above it.
            let before = book.list("tasks").iter().filter(|each| each["asked_by"].as_i64() == Some(id)).max_by_key(|each| each.id());
            let climbed = before.map(climb::taken_over).unwrap_or_default();
            let tool = new_task(book, &wish, "", false, json!({"kind": "feature", "asked_by": id, "climbed": climbed})).id();
            let tasks = book.list_mut("tasks");
            if let Some(at) = tasks.iter().position(|each| each.id() == tool) {
                let made = tasks.remove(at);
                let before = tasks.iter().position(|each| each.id() == id).unwrap_or(tasks.len());
                tasks.insert(before, made);
            }
            find_mut(book, id)?.list_mut("needs").push(tool.into());
            tool
        }
    };
    set_last_try(find_mut(book, id)?, "ended", format!("Waits for the tool of task {tool}.").into());
    event(book, "tool missing", json!({"task": id}));
    Ok(())
}

fn give_back(repo: &Repo, args: &Args, state: &str) -> Result<()> {
    let caller = repo.caller;
    if crate::wrap::away::unsent(repo, &args.id)? {
        return crate::wrap::away::hand_back(repo);
    }
    let words = words_from(caller, args.text())?;
    if state == "open" && tool_missing(&words) {
        tool_described(&words)?;
    }
    // Looked at before the list is held, as it reads the list itself.
    let book = repo.read()?;
    let unsaved = match find(&book, &args.id) {
        Ok(task) if task.str("state") == "running" => unnamed(repo, task, &[])?,
        _ => Vec::new(),
    };
    let (ran, saved, task) = repo.change(|book| {
        let mut task = find(book, &args.id)?.clone();
        let id = task.id();
        let now_state = task.str("state").to_string();
        if !(matches!(now_state.as_str(), "running" | "open") || now_state == "asking" && state == "asking" && !args.only.is_empty()) {
            return stop(format!("Task {id} is {now_state}."));
        }
        let elsewhere = repo.worker_slot().is_some_and(|slot| slot != 0 && task["slot"].as_i64() != Some(slot));
        if elsewhere || now_state == "running" && not_yours(repo, book, &task, &args.id)? {
            return stop(format!("Task {id} is not yours."));
        }
        let ran = now_state == "running";
        let who = me(caller, book);
        let managed = !book["manager"].is_null() && book.str("manager") != who && book["manager"] != "";
        if state == "open" && ran && !tool_missing(&words) && managed {
            let tried = now() - last_try(&task).num("at");
            if tried < TOO_SOON {
                return stop(format!(
                    "Not accepted. You had task {id} for {:.0} min, and nobody has really tried before {}. Go on with it now:\n\
                     \x20 Something is slow or was cut off? Run it with `agent task proof`. It goes on without you, and the same command again shows the result.\n\
                     \x20 Others build or measure? Do the parts that need no quiet computer first.\n\
                     \x20 A document asks for the Editor, a window or a live connection? Leave that out, and say so in `done`.\n\
                     \x20 Too large? Do the most important part completely, hand it in, and say what is left.\n\
                     \x20 The project's tools cannot do it: `stuck` with \"TOOL MISSING: ...\". Someone else must decide: agent task ask",
                    tried / 60.0,
                    (TOO_SOON / 60.0) as i64
                ));
            }
        }
        task["kept"] = "".into();
        release(repo, &mut task)?;
        let saved = if task.is("kept") { task.text("kept") } else { format!("branch agent-work/{id}") };
        task["state"] = state.into();
        task["finished"] = "".into();
        if state == "asking" {
            let shown = keep_pictures(repo, &words, &repo.here, &format!("{id}-question"), &|_| true)?;
            let open = if shown.is_empty() { String::new() } else { format!("  Open: {}", shown.join(" ")) };
            task["question"] = format!("{words}{open}").into();
            task["only"] = args.only.as_str().into();
            task["put"] = 0.into();
            keep(book, &task)?;
        } else if tool_missing(&words) {
            keep(book, &task)?;
            tool_first(book, id, &words)?;
        } else {
            if !task.is("tries") {
                task.list_mut("tries").push(json!({"who": who, "at": now(), "why": ""}));
            }
            let before = last_try(&task).text("failed");
            let failed = [before.as_str(), words.as_str()].iter().filter(|each| !each.is_empty()).copied().collect::<Vec<_>>().join("; ");
            set_last_try(&mut task, "failed", failed.into());
            keep(book, &task)?;
            event(book, "stuck", json!({"task": id}));
            crate::group::failed(book, id)?;
        }
        Ok((ran, saved, find(book, id)?.clone()))
    })?;
    if ran && !unsaved.is_empty() {
        caller.say(still_unsaved(repo, &unsaved));
    }
    if crate::group::is_group(&task) && task.str("state") == "dropped" {
        caller.say("The group failed twice and dissolved. Its members and their branches are available again. Stop.");
        return Ok(());
    }
    if !ran {
        caller.say("Saved. Were you told to start this task? Then stop. The manager runs: agent task");
        return Ok(());
    }
    talked(repo, &task);
    if crate::wrap::away::here(&repo.read()?).is_some() {
        repo.change(|book| {
            book["away_from"]["words"] = words.as_str().into();
            Ok(())
        })?;
        return crate::wrap::away::hand_back(repo);
    }
    let next = if state == "asking" { "Others continue while that is decided." } else { "Someone will take a new approach." };
    caller.say(format!("Saved. The work so far is in {saved}. {next} Stop."));
    Ok(())
}
