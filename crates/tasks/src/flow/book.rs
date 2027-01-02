//! The bundles in the list. Each holds its items, and the tries that workers made at it.
//!
//! A bundle is `waiting` for a worker, `running`, in `review`, `ready` (passed, but something keeps it off main),
//! `asking` the user, `accepted` or `dropped`. An item is `open`, `done`, `landed` or `dropped`.

use serde_json::{json, Value};

use crate::repo::{event, me, now, short, unlimited, Fields, Repo};
use crate::{stop, Result};

/// So many small wishes fill a bundle, or one large one. What is more goes to the next.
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
    !task.is("quick") && !task.is("held") && matches!(task.str("state"), "waiting" | "running") && left(task) < MOST && !handing_in(repo, task.id())
}

/// Those that this one starts after.
fn after(task: &Value) -> Vec<i64> {
    task["after"].as_array().map_or_else(|| task["after"].as_i64().into_iter().collect(), |all| all.iter().filter_map(Value::as_i64).collect())
}

/// The bundle that this one waits for: one before it that is still to be worked on. One that only waits for the user
/// holds up nobody.
pub(super) fn held_by<'a>(book: &'a Value, task: &Value) -> Option<&'a Value> {
    let after = after(task);
    book.list("tasks").iter().find(|each| after.contains(&each.id()) && !matches!(each.str("state"), "accepted" | "dropped" | "asking"))
}

/// Whoever waits for this bundle waits for these too, which were a part of it.
pub(super) fn also_after(book: &mut Value, id: i64, made: &[i64]) {
    for each in book.list_mut("tasks") {
        let mut all = after(each);
        if all.contains(&id) && !made.contains(&each.id()) {
            all.extend(made);
            each["after"] = all.into();
        }
    }
}

/// A worker found a bundle too much: each open item becomes a bundle of its own, as more thought makes it no smaller. Those
/// in `chain` follow each other, and come first in `open`. What is finished stays in this bundle. Without any the first open
/// item does, and with `begun`, work that is not finished, the first one goes on from it. Says all that there are now.
pub(super) fn split(book: &mut Value, id: i64, open: &[i64], chain: usize, begun: bool, found: &str) -> Result<Vec<i64>> {
    let task = find(book, id)?.clone();
    let finished = !items(&task, "done").is_empty();
    let found = if task.is("found") { format!("{found}\nAnd before that: {}", short(task.str("found"), 1500)) } else { found.to_string() };
    let mut made = Vec::new();
    for (at, number) in open.iter().enumerate() {
        let Some(item) = task.list("items").iter().find(|item| item.int("n") == *number) else { continue };
        if at == 0 && !finished {
            let first = find_mut(book, id)?;
            first["name"] = name_of(item.str("words")).into();
            first["found"] = found.as_str().into();
            first["state"] = "waiting".into();
            made.push(id);
            continue;
        }
        let before = if at > 0 && at < chain { made.last().copied() } else { (at == 0 && begun).then_some(id) };
        let new = new_bundle(book, &name_of(item.str("words")), &[item.str("words").to_string()], false);
        let piece = find_mut(book, new)?;
        for key in ["notes", "fails", "dearest", "app"] {
            piece[key] = task[key].clone();
        }
        for key in ["why", "size", "said_size", "area", "rest"] {
            piece["items"][0][key] = item[key].clone();
        }
        piece["after"] = before.into_iter().collect::<Vec<i64>>().into();
        piece["found"] = found.as_str().into();
        made.push(new);
    }
    let stays = if finished { None } else { open.first() };
    find_mut(book, id)?.list_mut("items").retain(|item| item.str("state") != "open" || Some(&item.int("n")) == stays);
    also_after(book, id, &made.iter().copied().filter(|each| *each != id).collect::<Vec<_>>());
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
