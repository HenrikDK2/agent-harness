//! `proof`: the check that shows the result.

use serde_json::{json, Value};
use std::collections::BTreeSet;

use super::checks::{last_proof, not_moved, rewritten, same_again, take_proof, tell_made, long, TIMED_OUT};
use super::copies::{prepare, tidy, with_live_files};
use super::landing::unnamed;
use super::problems::talked;
use super::real::not_to_match;
use super::repo::{dirty, find, find_mut, names, now, Fields, Repo};
use super::repo::text;
use super::workflows::flow;
use super::{outlive, stop, Args, Error, Result};
use super::claim::{last_try, mine, set_last_try, in_use};

/// A long run gives the whole list at the start, and shows at the end that all of it is right. For what lies between it is a waste, and no worker keeps to that by itself.
fn once(repo: &Repo, args: &Args) -> Result<bool> {
    let task = repo.change(|book| {
        let task = find(book, &args.id)?.clone();
        let other = args.command.as_deref().is_some_and(|command| command != task.str("proof"));
        if task.str("state") != "running" || !task.is("proof") || other || outlive::pending(repo, task.id()) {
            return Ok(None);
        }
        mine(repo, book, &args.id)?;
        Ok(Some(find(book, &args.id)?.clone()))
    })?;
    let Some(task) = task else { return Ok(false) };
    let last = last_proof(repo, &task);
    let path = repo.slot(task.text("slot"));
    if !task["before"].is_null() {
        let same = same_again(repo, &task, &path)?;
        if same.as_object().is_some_and(|same| !same.is_empty()) {
            repo.caller.say(format!(
                "Nothing changed since the last run, so it was not run again. It took {:.0} s and said:\nexit {}\n{}",
                same.num("seconds"),
                same["shown"].text("code"),
                same["shown"].str("text")
            ));
            // For a new worker that changed nothing, this is its run too: else `done` never takes it.
            let ran = same["shown"]["code"].as_i64() == Some(0);
            repo.change(|book| {
                find_mut(book, &args.id)?["proven"] = ran.into();
                Ok(())
            })?;
            talked(repo, &task);
            return Ok(true);
        }
    }
    if last.num("seconds") >= long() && had_its_one(&task) {
        return stop(format!("Not run. The whole run takes {:.0} min, and this try had its one. {}", last.num("seconds") / 60.0, work_through(repo, &task, args)));
    }
    Ok(false)
}

/// A try gets one long run, however the command is written. The one that `done` makes for the end is not counted.
fn had_its_one(task: &Value) -> bool {
    last_try(task).is("full") && !last_try(task).is("handing_in") && flow(task).stages.is_empty()
}

fn work_through(repo: &Repo, task: &Value, args: &Args) -> String {
    // Speed work has a way of its own, which its start text gives.
    let how = if flow(task).name == "speed" { "as your way of speed work says" } else { "each thing tried alone with the smallest command that shows it (one test, one crate, one page)" };
    format!(
        "Work through ALL that it listed first, {how}. \
         Its list is still here: {}-now.log and -before.log. All of it right? Then agent task done {} \"WHAT CHANGED\", which runs the whole once more by itself.",
        text(&repo.home.join("logs").join(task.id().to_string())),
        args.id
    )
}

/// A `before` taken after the work had begun proves nothing. So the program runs the proof on the version before the work,
/// in the clean copy for that: once a try for each command, not where a run takes long, and not where a part of the work is on main.
pub fn true_before(repo: &Repo, task: &mut Value, start: &str) -> Result<()> {
    if !task.is("proof") || !task["before"].is("late") || task.is("landed") || last_proof(repo, task).num("seconds") >= long() {
        return Ok(());
    }
    if !crate::people::once(repo, &format!("before {} {} {}", task.id(), last_try(task)["at"], task.str("proof")))? {
        return Ok(());
    }
    let folder = repo.slots.join("base");
    let mut shown = {
        let _held = repo.lock("base", "", None)?;
        prepare(repo, &folder, start, false)?;
        take_proof(repo, task, &folder, "true-before", true, long())?
    };
    // A proof that needs what the work added fails there, and then the late pictures say more than its error.
    if shown.int("code") == i64::from(TIMED_OUT) || shown.is("code") && !shown.is("pictures") && task["before"].is("pictures") {
        return Ok(());
    }
    shown["late"] = false.into();
    shown["live"] = json!([]);
    repo.change(|book| {
        find_mut(book, &task.id().to_string())?["before"] = shown.clone();
        Ok(())
    })?;
    repo.caller.say(format!("Your `before` was taken after the work had begun, so the program ran the proof on the version before it. BEFORE  exit {}\n{}", shown.int("code"), shown.str("text")));
    task["before"] = shown;
    Ok(())
}

pub fn proof(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    if !args.here && (once(repo, args)? || outlive::attend(repo, args)?) {
        return Ok(());
    }
    let command = args.command.as_deref().unwrap_or("");
    let (task, running, first, cut, hand_in) = repo.change(|book| {
        let running = find(book, &args.id)?.str("state") == "running";
        if running {
            mine(repo, book, &args.id)?;
        }
        not_to_match(book, command)?;
        let task = find_mut(book, &args.id)?;
        if !command.is_empty() && command != task.str("proof") {
            if matches!(task.str("state"), "judging" | "accepted") {
                return stop(format!("Task {} is {}. Its proof cannot change now.", task.id(), task.str("state")));
            }
            let old = task["proof"].clone();
            if task.is("proof") && task.is("tries") && !task.list("changed_proof").contains(&old) {
                task.list_mut("changed_proof").push(old);
            }
            task["proof"] = command.into();
            task["before"] = Value::Null;
            task["shaky"] = false.into();
            task["proof_failed"] = "".into();
        }
        if !task.is("proof") {
            return stop(format!("Say how to see it: agent task proof {} \"COMMAND\"", task.id()));
        }
        let first = task["before"].is_null() && matches!(task.str("state"), "running" | "open");
        let cut = if running && had_its_one(task) { long() } else { 0.0 };
        let hand_in = last_try(task).is("handing_in");
        if hand_in {
            set_last_try(task, "handing_in", false.into()); // For this one run.
        }
        Ok((task.clone(), running, first, cut, hand_in))
    })?;
    let (task, turned) = match running.then(|| crate::people::noticed(repo, &task, &repo.slot(task.text("slot")))).transpose()?.flatten() {
        Some(told) => (find(&repo.read()?, &args.id)?.clone(), Some(told)),
        None => (task, None),
    };
    // Never where people work, as a proof may write files. A worker's runs in its copy with the live edits on top, as it will be on main.
    let mut late = first && task.is("landed");
    let mut live = Vec::new();
    let folder = if running { repo.slot(task.text("slot")) } else { repo.slots.join("base") };
    let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if running {
        if repo.is_free(&format!("done-{name}")) {
            tidy(caller, &folder)?;
        }
        let mine_now = dirty(caller, &folder, &[])?;
        if !late && first {
            late = !mine_now.is_empty() || !names(caller, &["diff", "--name-only", &format!("{}...HEAD", repo.main)], &folder)?.is_empty();
        }
        live = unnamed(repo, &task, &[])?.into_iter().filter(|name| !mine_now.contains(name)).collect();
    }
    let shown = {
        let _held = if running { repo.lock(&format!("done-{name}"), &in_use(task.id()), None)? } else { repo.lock("base", "", None)? };
        if !running {
            prepare(repo, &folder, &repo.main, false)?;
        }
        with_live_files(repo, &folder, &live, || {
            let before: BTreeSet<String> = dirty(caller, &folder, &[])?.into_iter().collect();
            let again = !hand_in || !super::checks::good_is_proof(&task);
            let mut shown = take_proof(repo, &task, &folder, if first { "before" } else { "now" }, again, cut)?;
            shown["late"] = late.into();
            shown["live"] = if first { live[..live.len().min(10)].to_vec().into() } else { json!([]) };
            if running {
                let wrote = rewritten(caller, &folder, &before)?;
                if !wrote.is_empty() {
                    caller.say(not_moved(repo, &task, &folder, &wrote)?);
                }
            }
            Ok(shown)
        })?
    };
    let code = shown.int("code") as i32;
    if cut != 0.0 && code == TIMED_OUT {
        caller.say(format!("{}\nStopped: this try had its one long run. {}", shown.str("text"), work_through(repo, &task, args)));
        return Err(Error::Exit(TIMED_OUT));
    }
    repo.change(|book| {
        if running && last_proof(repo, &task).num("seconds") >= long() {
            set_last_try(find_mut(book, &args.id)?, "full", true.into());
        }
        let own = find_mut(book, &args.id)?;
        own["proven"] = (code == 0).into();
        own["measures"] = shown["measures"].clone();
        own["shown"] = json!({"pictures": shown["pictures"], "views": shown["views"], "at": now()});
        if first {
            own["before"] = shown.clone();
        }
        Ok(())
    })?;
    let made = if running { tell_made(repo, &task)? } else { String::new() };
    caller.say(format!("{}  exit {code}  in {}\n{}{made}", if first { "BEFORE" } else { "NOW" }, text(&folder), shown.str("text")));
    if shown.is("pictures") {
        let mut open = shown.strs("pictures");
        open.extend(task.strs("reference"));
        caller.say(format!("Open: {}", open.join(" ")));
        let now = find(&repo.read()?, &args.id)?.clone();
        if running && first && crate::workflows::pictured(&now) {
            caller.say(format!("{} {}.\n{}", super::brief::LOOK_ORDER, crate::workflows::ORDER, super::brief::SPEED_LAST));
        }
    }
    // Not of how it was before the work.
    if let Some(said) = crate::layout::beneath(repo, &task, &shown).filter(|_| running && (!first || late)) {
        caller.say(said);
    }
    if late {
        caller.say("You had already changed something, so this does not show how it was. `done` tries to redo it.");
    } else if shown.is("live") {
        caller.say(format!("Live files had already changed, by you or someone else: {}. The judge is told.", shown.strs("live").join(", ")));
    } else if first && code == 0 && !shown.is("pictures") {
        caller.say("It already succeeds, so it proves little. Prefer a command that fails until the task is done.");
    }
    if let Some(told) = turned {
        caller.say(told);
    }
    // Here there is still time to stop.
    if running {
        talked(repo, &task);
    }
    Ok(())
}
