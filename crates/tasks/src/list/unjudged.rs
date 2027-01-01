//! `agent task judges off`: on the user's word nobody judges. What is handed in and passes the project's check counts, and
//! what was known to be wrong with it is noted, for the day when all faults are repaired together.

use serde_json::{json, Value};

use super::builder::start_builder;
use super::repo::{closed, event, find, find_mut, first_in_line, now, short, words_from, Fields, Repo};
use super::{stop, Args, Result};

/// Whether the user wants no judge. Their words.
pub(crate) fn off(book: &Value) -> bool {
    book.is("unjudged")
}

pub fn judges(repo: &Repo, args: &Args) -> Result<()> {
    if repo.worker_slot().is_some() {
        return stop("Only the manager passes on the user's words. Your work is handed in with `done`.");
    }
    let caller = repo.caller;
    match args.verdict.as_deref().unwrap_or("") {
        "" => {
            let book = repo.read()?;
            caller.say(if off(&book) { format!("Judges are off: {}", book.text("unjudged")) } else { "Judges are on.".into() });
            for line in noted(&book) {
                caller.say(line);
            }
        }
        "off" => {
            let words = words_from(caller, args.text())?;
            let taken = repo.change(|book| {
                book["unjudged"] = words.as_str().into();
                event(book, "judges", json!({"on": false}));
                // What only a judge sent back goes online as it was handed in. Damage that one found is repaired first.
                let refused: Vec<i64> = book.list("tasks").iter().filter(|task| task.str("state") == "open").map(Fields::id).collect();
                let mut taken = Vec::new();
                for id in refused {
                    let mut task = find(book, id)?.clone();
                    if crate::parts::take_enough(repo, book, &mut task).is_ok() {
                        *find_mut(book, id)? = task;
                        taken.push(id.to_string());
                    }
                }
                Ok(taken)
            })?;
            start_builder(repo)?;
            let too = if taken.is_empty() { String::new() } else { format!(" Sent back only by a judge, so taken as they were handed in: {}.", taken.join(", ")) };
            caller.say(format!("No judge looks any more. The project's check stays, and what fails it still comes back.{too}\nWhat was known to be wrong is noted: agent task judges\nNow run: agent task"));
        }
        "on" => {
            repo.change(|book| {
                book["unjudged"] = "".into();
                let mut notes = Vec::new();
                for task in book.list_mut("tasks") {
                    if task.is("noted") {
                        let found = task.strs("noted").into_iter().map(String::from).collect();
                        notes.push((task.id(), found));
                        task["noted"] = Value::Null;
                    }
                }
                for (id, found) in notes {
                    crate::judge::keep_finds(book, id, found);
                }
                event(book, "judges", json!({"on": true}));
                Ok(())
            })?;
            caller.say("Judges look again, at all that is handed in from now on.");
        }
        _ => return stop("agent task judges [off \"USER'S WORDS\" | on]"),
    }
    Ok(())
}

/// Each known fault of work that no judge saw, with its task.
pub(crate) fn noted(book: &Value) -> Vec<String> {
    let of = |task: &Value| task.strs("noted").into_iter().map(|each| format!("  {}: {each}", task.id())).collect::<Vec<_>>();
    book.list("tasks").iter().filter(|task| task.str("state") != "dropped").flat_map(of).collect()
}

/// The yes that nobody has to give. Called with every change of the list, so no way to hand in goes round it.
pub(crate) fn pass(book: &mut Value) -> Result<()> {
    if !off(book) {
        return Ok(());
    }
    let handed: Vec<i64> = book.list("tasks").iter().filter(|task| task.str("state") == "judging").map(Fields::id).collect();
    for id in handed {
        let mut task = find(book, id)?.clone();
        if !crate::outline::waiting(book, &task).is_empty() {
            continue;
        }
        let left = crate::parts::left_over(task.str("message")).unwrap_or_default();
        let mut findings: Vec<String> = crate::judge::last_issues(&task).map(String::from).collect();
        findings.extend(left.split(';').map(str::trim).filter(|each| !each.is_empty()).map(String::from));
        for each in findings {
            let each = short(&each, 400);
            if !task.strs("noted").contains(&each.as_str()) {
                task.list_mut("noted").push(each.into());
            }
        }
        crate::parts::clear_enough(&mut task);
        for key in ["issues", "still"] {
            task[key] = json!([]);
        }
        for key in ["rest", "split", "agreed", "looked"] {
            task[key] = Value::Null;
        }
        // Each stage has its one try, as the next one builds on it.
        let (stages, stage) = (crate::workflows::names(&task), task.int("stage") as usize);
        let further = if crate::judge::in_parts(&task) && !task.is("formed") {
            task["formed"] = true.into();
            stages.get(stage)
        } else if stage + 1 < stages.len() {
            task["stage"] = (stage + 1).into();
            stages.get(stage + 1)
        } else {
            None
        };
        if let Some(further) = further {
            crate::parts::go_on(&mut task, format!("All before {further} is handed in. Now {further}."));
        } else if task.is("see") {
            task["state"] = "queued".into();
            task["passed"] = true.into();
            task["queued"] = now().into();
            task["see"] = "".into();
        } else {
            task["state"] = "accepted".into();
            task["told"] = false.into();
            closed(&mut task);
        }
        event(book, "unjudged", json!({"task": id}));
        *find_mut(book, id)? = task.clone();
        crate::outline::judged(book, &task, stage);
        if further.is_some() {
            first_in_line(book, id);
        }
    }
    Ok(())
}
