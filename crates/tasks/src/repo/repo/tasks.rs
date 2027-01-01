//! The tasks in the list.

use crate::outline::Outlines;
use serde_json::{json, Value};
use std::fmt::Display;
use crate::{stop, Result};
use super::*;

// ---------------------------------------------------------------- tasks
// `book` is the list. A function that changes a task takes `book` and the task's id, or a task borrowed from
// nothing else. Python often passes both a task and the book it is in: give a clone of the task where it is
// only read, and write changes with `find_mut`.

/// The task by its number. A worker may add the try, as in 3.2.
pub fn find(book: &Value, key: impl Display) -> Result<&Value> {
    let at = position(book, &key.to_string())?;
    Ok(&book["tasks"][at])
}

pub fn find_mut(book: &mut Value, key: impl Display) -> Result<&mut Value> {
    let at = position(book, &key.to_string())?;
    Ok(&mut book["tasks"][at])
}

fn position(book: &Value, key: &str) -> Result<usize> {
    let key = key.trim_start_matches(['#', 'T', 't']).split('.').next().unwrap_or_default();
    match book.list("tasks").iter().position(|task| task.text("id") == key) {
        Some(at) => Ok(at),
        None => stop(format!("There is no task {key}. See `agent task show`.")),
    }
}

/// Whether it is no longer the try that was seen: dropped, corrected, or begun anew.
pub fn moved_on(book: &Value, task: &Value) -> Result<bool> {
    let own = find(book, task.id())?;
    Ok(own.str("state") != task.str("state") || own.list("tries").len() != task.list("tries").len())
}

/// `more` is an object: further fields, or other values for these.
pub fn new_task<'a>(book: &'a mut Value, words: &str, proof: &str, top: bool, more: Value) -> &'a mut Value {
    let mut task = json!({"id": book["next"], "words": [words], "state": "open", "proof": proof, "changed_proof": [], "issues": [],
        "tries": [], "needs": [], "slot": null, "before": null, "after": null, "landed": [], "added": now()});
    merge(&mut task, more);
    book["next"] = (book.int("next") + 1).into();
    let tasks = book.list_mut("tasks");
    let cleanup = !task.is("style_cleanup") && tasks.last().is_some_and(|each| each.is("style_cleanup") && each.str("state") == "open");
    if let Some(last) = tasks.last_mut().filter(|_| cleanup) {
        last.list_mut("behind").push(task.id().into());
    }
    let at = if top { 0 } else { tasks.len() - usize::from(cleanup) };
    tasks.insert(at, task);
    &mut tasks[at]
}

pub fn first_in_line(book: &mut Value, id: i64) {
    let tasks = book.list_mut("tasks");
    if let Some(at) = tasks.iter().position(|task| task.id() == id && !task.is("style_cleanup") && !task.is("finds")) {
        tasks[..=at].rotate_right(1);
    }
}

/// The parts of the project and their rules, as the research of a new one wrote them.
pub const PAGE: &str = "ARCHITECTURE.md";

pub fn follow() -> String {
    format!("{PAGE} says the parts of the project, what each may use of the others, where new things go and how long a small change may take.")
}

/// The open research of a new project, when this task writes code and so waits for it.
pub fn research_first(book: &Value, task: &Value) -> Result<Option<i64>> {
    let open = book.list("tasks").iter().find(|each| each.str("fault") == "new project" && !matches!(each.str("state"), "accepted" | "dropped"));
    let Some(research) = open else { return Ok(None) };
    let writes = !repairing(book, task) && crate::workflows::flow(task).result != "words" && !matches!(crate::workflows::kind(task).as_str(), "text" | "art");
    Ok(writes.then(|| research.id()))
}

/// The plan that added this task, while it is not accepted. Most plans are sent back, so work begun before that is often thrown away.
/// A dropped plan holds nothing back: the lead hears which tasks it left.
pub fn unjudged_plan(book: &Value, task: &Value) -> Result<Option<i64>> {
    if !task.is("planned_by") {
        return Ok(None);
    }
    let plan = task.int("planned_by");
    Ok((!matches!(find(book, plan)?.str("state"), "accepted" | "dropped")).then_some(plan))
}

/// The unfinished tasks that must come before this one: its parts, those the manager put before it, and the plan that added it.
/// A repair of the way of working waits for its parts and for what the manager put it behind, as all other work meets its fault until it is done.
pub fn waits_for(book: &Value, task: &Value) -> Result<Vec<i64>> {
    waits_among(&Outlines::of(book), task)
}

/// The same for one of several tasks of one list.
pub fn waits_among(outlines: &Outlines, task: &Value) -> Result<Vec<i64>> {
    unfinished(outlines, task, crate::real::proves(outlines, task)?, true)
}

/// The same without what only `proves` puts there: that order gives way to the manager's.
pub fn waits_for_real(book: &Value, task: &Value) -> Result<Vec<i64>> {
    unfinished(&Outlines::of(book), task, Vec::new(), true)
}

/// These tasks and all that must be done before them.
pub fn with_before(book: &Value, mut all: Vec<i64>) -> Result<Vec<i64>> {
    let (outlines, mut at) = (Outlines::of(book), 0);
    while at < all.len() {
        for more in unfinished(&outlines, find(book, all[at])?, Vec::new(), false)? {
            if !all.contains(&more) {
                all.push(more);
            }
        }
        at += 1;
    }
    Ok(all)
}

/// What holds a task beside the outlines of others: the plan that added it, the research, its parts, and what the manager
/// put it behind. `release`: not one that it only needs the outline of, once that is approved.
pub fn orders(outlines: &Outlines, task: &Value, release: bool) -> Result<Vec<i64>> {
    let book = outlines.book;
    let fault = task.is("fault");
    let mut before: Vec<i64> = task.list("needs").iter().filter_map(Value::as_i64).collect();
    if !fault {
        before.extend(unjudged_plan(book, task)?);
    }
    // What the manager put a repair behind holds it too; what an older list left there does not.
    if !fault || task.is("ordered") {
        let holds = |id: &i64| !release || !find(book, id).is_ok_and(|other| outlines.released(task, other));
        before.extend(task.list("behind").iter().filter_map(Value::as_i64).filter(holds));
    }
    if !fault {
        before.extend(research_first(book, task)?);
    }
    Ok(before)
}

fn unfinished(outlines: &Outlines, task: &Value, proving: Vec<i64>, release: bool) -> Result<Vec<i64>> {
    let mut before = orders(outlines, task, release)?;
    if !task.is("fault") {
        before.extend(proving);
        before.extend(outlines.waiting(task));
    }
    let mut waits = Vec::new();
    for each in before {
        if !waits.contains(&each) && !matches!(find(outlines.book, each)?.str("state"), "accepted" | "dropped") {
            waits.push(each);
        }
    }
    Ok(waits)
}

pub fn failures(task: &Value) -> Vec<&str> {
    task.list("tries").iter().map(|each| each.str("failed")).filter(|why| !why.is_empty()).collect()
}

pub fn closed(task: &mut Value) {
    if !task.is("first_closed") {
        task["first_closed"] = task.get("closed").and_then(Value::as_f64).unwrap_or_else(now).into();
    }
    task["closed"] = now().into();
}

/// `more` is an object with the event's other fields.
pub fn event(book: &mut Value, kind: &str, more: Value) {
    let mut event = json!({"at": now(), "kind": kind});
    merge(&mut event, more);
    book.list_mut("events").push(event);
}

/// The pictures that both judges accepted last.
pub fn beside(book: &Value, task: &Value) -> Vec<String> {
    book.list("standard")
        .iter()
        .filter(|pair| pair.get(0) != task.get("id"))
        .filter_map(|pair| pair.get(1)?.as_str())
        .filter(|picture| path(picture).exists())
        .map(String::from)
        .collect()
}

pub fn repairing(book: &Value, task: &Value) -> bool {
    task.is("fault")
        || book.list("tasks").iter().any(|each| {
            each.list("needs").iter().any(|need| need.as_i64() == Some(task.id())) && !matches!(each.str("state"), "accepted" | "dropped") && repairing(book, each)
        })
}

/// The first words of a task that repairs a fault in the way of working.
pub fn fault_words(text: &str) -> String {
    format!("Fix the way of working: {text}\nChange the cause, not the symptom. Never loosen a check to get past it. Is `agent` itself at fault? Then ask the user.")
}

/// Whether main waits for this task to pass its own check again, itself or what that repair needs first.
pub fn mends_main(book: &Value, task: &Value) -> bool {
    task.str("fault") == "main fails" && !task.is("style_only")
        || book.list("tasks").iter().any(|each| {
            each.list("needs").iter().any(|need| need.as_i64() == Some(task.id())) && !matches!(each.str("state"), "accepted" | "dropped") && mends_main(book, each)
        })
}

/// Both are about the project's check, which two workers would change at once, so they are one repair.
const CHECK_FAULTS: [&str; 2] = ["slow check", "optimized check"];

/// The open task that repairs this fault in the way of working, made or reopened when there is none.
pub fn fault_task<'a>(book: &'a mut Value, name: &str, text: &str) -> &'a mut Value {
    let mut text = text.to_string();
    // A check is one command with one time, so which part of it is slow only a look can tell.
    if name == "slow check" {
        text += "\nLead, before anyone starts it: find out from the times in .git/agent/logs whether building or testing takes it. Testing? Then `agent task drop` this one, \
                 and add a speed task for the tests. Building? Then this task makes the quick build quick: only what changed is built again, code split into parts that build \
                 by themselves, one cache for all copies, a quick linker, no optimizing, tools started once. Its proof: the time of the same small change, before and after.";
    }
    let text = text.as_str();
    let other = book.list("tasks").iter().position(|task| {
        let fault = task.str("fault");
        CHECK_FAULTS.contains(&name) && CHECK_FAULTS.contains(&fault) && fault != name && !matches!(task.str("state"), "accepted" | "dropped")
    });
    if let Some(at) = other {
        let task = &mut book["tasks"][at];
        if !task.strs("also").contains(&name) {
            task.list_mut("also").push(name.into());
            task.list_mut("words").push(format!("Also in this check: {text}").into());
        }
        return task;
    }
    let Some(at) = book.list("tasks").iter().rposition(|task| task.str("fault") == name && !task.is("style_only")) else {
        return new_task(book, &fault_words(text), "", true, json!({"fault": name}));
    };
    let task = &mut book["tasks"][at];
    if !matches!(task.str("state"), "accepted" | "dropped") {
        return &mut book["tasks"][at];
    }
    let words = task.list_mut("words");
    words.truncate(1);
    if name == "main fails" {
        words[0] = fault_words(text).into(); // What it failed with last time is not what it fails with now.
    }
    words.push(format!("It came back: {text}").into());
    // Back within a day: that repair did not work, and counts as a failed try. The daily check always comes back.
    let mut tries: Vec<Value> = Vec::new();
    if name != "daily" && now() - task.num("closed") < DAY {
        tries = task.list("tries").iter().filter(|each| each.is("back")).cloned().collect();
        let last = task.list("tries").last();
        let ran = |key: &str| last.map_or("", |each| each.str(key)).to_string();
        // A part of a broken main counts, so that it comes back is no failure of the one who repaired that part.
        let failed = format!("accepted, but it came back: {}", short(text, 160));
        let closer = if name == "main fails" && !tries.iter().any(|each| each.str("failed") == failed) { "a part of it was repaired" } else { "" };
        tries.push(json!({"who": "", "at": now(), "why": "", "back": true, "model": ran("model"), "effort": ran("effort"), "closer": closer, "failed": failed}));
    }
    // A new round. What proved the last one says nothing about this one.
    merge(task, json!({"state": "open", "added": now(), "told": false, "judged": 0, "proof": "", "before": null, "after": null, "landed": [], "tries": tries,
        "issues": [], "still": [], "changed_proof": [], "message": "", "restarted": 0, "looked": null, "also": []}));
    let id = task.id();
    first_in_line(book, id);
    &mut book["tasks"][0]
}

// ---------------------------------------------------------------- what the above stands on

/// `task.update(more)`
fn merge(into: &mut Value, more: Value) {
    if let (Value::Object(into), Value::Object(more)) = (into, more) {
        into.extend(more);
    }
}
