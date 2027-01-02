//! The bundles in the list. Each holds its items, and the tries that workers made at it.
//!
//! A bundle is `waiting` for a worker, `running`, in `review`, `ready` (passed, but something keeps it off main),
//! `asking` the user, `accepted` or `dropped`. An item is `open`, `done`, `landed` or `dropped`.

use serde_json::{json, Value};

use crate::repo::{event, me, now, short, unlimited, Fields, Repo};
use crate::{stop, Result};

/// More than this many items are the next bundle.
pub(super) const MOST: usize = 10;
/// Which form the list has.
const FORM: i64 = 2;
const ASIDE: &str = "tasks-before-reset.json";

/// A list of the earlier form is put aside, and nothing of it is lost: its branches stay, and the lead hears of it.
pub(super) fn begin(repo: &Repo) -> Result<()> {
    if repo.file.is_file() && repo.glance()?.int("form") == FORM {
        return Ok(());
    }
    repo.change(|book| {
        if book.int("form") == FORM {
            return Ok(());
        }
        let left = book.list("tasks").iter().filter(|task| !matches!(task.str("state"), "accepted" | "dropped")).count();
        let mut new = json!({"form": FORM, "next": book.int("next").max(1), "paused": "", "tasks": [], "events": []});
        for key in ["shared", "manager"] {
            if book.is(key) {
                new[key] = book[key].clone();
            }
        }
        if !book.list("tasks").is_empty() {
            let aside = repo.home.join(ASIDE);
            std::fs::copy(&repo.file, &aside)?;
            if left > 0 {
                new["told"] = format!("The list of before is in {}, with {left} unfinished wishes. Their work is on branches agent-work/NUMBER. Tell the user, and add again what they still want.", aside.display()).into();
            }
        }
        *book = new;
        Ok(())
    })
}

pub(super) fn find(book: &Value, id: i64) -> Result<&Value> {
    book.list("tasks").iter().find(|task| task.id() == id).map_or_else(|| stop(format!("There is no bundle {id}. See: agent task show")), Ok)
}

pub(super) fn find_mut(book: &mut Value, id: i64) -> Result<&mut Value> {
    find(book, id)?;
    let Some(task) = book.list_mut("tasks").iter_mut().find(|task| task.id() == id) else { return stop("It is gone.") };
    Ok(task)
}

pub(super) fn item_mut(task: &mut Value, number: i64) -> Result<&mut Value> {
    let id = task.id();
    let found = task.list_mut("items").iter_mut().find(|item| item.int("n") == number);
    found.map_or_else(|| stop(format!("Bundle {id} has no item {number}.")), Ok)
}

pub(super) fn items<'a>(task: &'a Value, state: &str) -> Vec<&'a Value> {
    task.list("items").iter().filter(|item| item.str("state") == state).collect()
}

/// Those that are wanted and not on main yet.
pub(super) fn left(task: &Value) -> usize {
    task.list("items").iter().filter(|item| matches!(item.str("state"), "open" | "done")).count()
}

pub(super) fn add_items(task: &mut Value, wishes: &[String]) {
    let mut next = task.list("items").iter().map(|item| item.int("n")).max().unwrap_or(0);
    for wish in wishes {
        next += 1;
        task.list_mut("items").push(json!({"n": next, "words": wish, "state": "open", "said": "", "why": [], "commits": [], "live": [], "at": now()}));
    }
    // What was passed is no longer all of it.
    task["passed"] = false.into();
}

pub(super) fn new_bundle(book: &mut Value, name: &str, wishes: &[String], quick: bool) -> i64 {
    let id = book.int("next").max(1);
    book["next"] = (id + 1).into();
    let mut task = json!({"id": id, "name": name, "state": "waiting", "quick": quick, "fails": 0, "dearest": false, "app": "", "slot": null, "items": [], "tries": [], "notes": [], "fault": "", "at": now()});
    add_items(&mut task, wishes);
    book.list_mut("tasks").push(task);
    id
}

pub(super) fn called(task: &Value) -> String {
    format!("{} \"{}\"", task.id(), task.str("name"))
}

/// The first words of a wish, as a name.
pub(super) fn name_of(wish: &str) -> String {
    short(wish.lines().next().unwrap_or(wish), 50)
}

pub(super) fn branch(id: i64) -> String {
    format!("agent-work/{id}")
}

pub(super) fn who(task: &Value) -> &str {
    task.list("tries").last().map_or("", |one| one.str("who"))
}

/// How many more workers may start now.
pub(super) fn places(repo: &Repo, book: &Value) -> usize {
    if unlimited(repo.caller) {
        return usize::MAX;
    }
    let at_work = book.list("tasks").iter().filter(|task| task.str("state") == "running" && !task.is("quick")).count();
    (repo.config().workers.max(0) as usize).saturating_sub(at_work)
}

pub(super) fn handing_in(repo: &Repo, id: i64) -> bool {
    !repo.is_free(&format!("handin-{id}"))
}

/// Whether wishes can still join this bundle.
pub(super) fn joinable(repo: &Repo, task: &Value) -> bool {
    !task.is("quick") && matches!(task.str("state"), "waiting" | "running") && left(task) < MOST && !handing_in(repo, task.id())
}

/// The bundle that this one waits for: the one before it that is still to be worked on. One that only waits for the user
/// holds up nobody.
pub(super) fn held_by<'a>(book: &'a Value, task: &Value) -> Option<&'a Value> {
    let after = task.int("after");
    book.list("tasks").iter().find(|each| after > 0 && each.id() == after && !matches!(each.str("state"), "accepted" | "dropped" | "asking"))
}

/// A worker found a bundle too much and changed nothing: each open item becomes a bundle of its own, one after another, as
/// more thought makes it no smaller. What it found goes to all of them, so that nobody reads it all again.
pub(super) fn split(book: &mut Value, id: i64, order: &[i64], found: &str) -> Result<Vec<i64>> {
    let task = find(book, id)?.clone();
    let words: Vec<String> = order.iter().filter_map(|number| task.list("items").iter().find(|item| item.int("n") == *number)).map(|item| item.str("words").to_string()).collect();
    let mut made = vec![id];
    for wish in &words[1..] {
        let new = new_bundle(book, &name_of(wish), std::slice::from_ref(wish), false);
        let piece = find_mut(book, new)?;
        for key in ["notes", "fails", "dearest", "app"] {
            piece[key] = task[key].clone();
        }
        piece["after"] = made[made.len() - 1].into();
        piece["found"] = found.into();
        made.push(new);
    }
    // Whoever waited for the whole waits for its last piece.
    let last = made[made.len() - 1];
    for each in book.list_mut("tasks") {
        if each.int("after") == id && !made.contains(&each.id()) {
            each["after"] = last.into();
        }
    }
    let first = find_mut(book, id)?;
    first["name"] = name_of(&words[0]).into();
    first["found"] = found.into();
    first["state"] = "waiting".into();
    first.list_mut("items").retain(|item| item.str("state") != "open" || item.int("n") == order[0]);
    event(book, "split", json!({"task": id, "into": made}));
    Ok(made)
}

/// The last try failed for real: the next one is a step up, or after the third the user is asked.
pub(super) fn climb(book: &mut Value, id: i64, why: &str) -> Result<()> {
    event(book, "failed", json!({"task": id, "why": short(why, 300)}));
    let task = find_mut(book, id)?;
    let fails = task.int("fails") + 1;
    task["fails"] = fails.into();
    task["dearest"] = (fails >= 2).into();
    if let Some(last) = task.list_mut("tries").last_mut() {
        last["failed"] = why.into();
    }
    if fails >= 3 {
        task["state"] = "asking".into();
        task["question"] = format!("Three tries failed, the last because: {why}").into();
    } else {
        task["state"] = "waiting".into();
    }
    Ok(())
}

/// Whoever leads is the last one to ask from outside a copy that is no worker and no reviewer.
pub(super) fn lead(repo: &Repo, book: &mut Value) {
    let me = me(repo.caller, book);
    if me.is_empty() || repo.worker_slot().is_some() || book.str("manager") == me {
        return;
    }
    let helps = book.list("tasks").iter().any(|task| !task.is("quick") && (task.list("tries").iter().any(|one| one.str("who") == me) || task.str("reviewer") == me));
    if !helps {
        book["manager"] = me.into();
    }
}

/// What main's history says of it.
pub(super) fn all_done_name(task: &Value) -> String {
    let said: Vec<&str> = items(task, "done").iter().map(|item| item.str("said")).collect();
    match &said[..] {
        [one] if task.is("quick") => (*one).to_string(),
        said => format!("{}\n\n{}\n\nBundle: {}", task.str("name"), said.iter().map(|line| format!("- {line}")).collect::<Vec<_>>().join("\n"), task.id()),
    }
}
