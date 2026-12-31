//! A worker's claim on a task: whose it is, and since when.

use serde_json::{json, Value};

use super::repo::{find, find_mut, me, now, Fields, Repo};
use super::repo::text;
use super::{stop, Result};

/// Seconds. A worker without any sign of life for this long has lost its task.
pub const SILENT: f64 = 2.0 * 3600.0;
/// Nobody has really tried before that. Those who gave up earlier all had an excuse.
pub(crate) const TOO_SOON: f64 = 10.0 * 60.0;

pub(crate) fn in_use(key: i64) -> String {
    format!("A command is already running for task {key}. Wait until that one finishes, then run this again.")
}

/// The last `count` of a list.
pub(crate) fn last<T>(list: &[T], count: usize) -> &[T] {
    &list[list.len().saturating_sub(count)..]
}

/// The last try of a task, {} if none.
pub(crate) fn last_try(task: &Value) -> Value {
    task.list("tries").last().cloned().unwrap_or_else(|| json!({}))
}

pub(crate) fn set_last_try(task: &mut Value, key: &str, value: Value) {
    if let Some(it) = task.list_mut("tries").last_mut() {
        it[key] = value;
    }
}

/// Put a changed task back where it is in the list.
pub(crate) fn keep(book: &mut Value, task: &Value) -> Result<()> {
    *find_mut(book, task.id())? = task.clone();
    Ok(())
}

/// Whether someone else has the task now, by the agent's ID, or else by the try it names.
pub(crate) fn not_yours(repo: &Repo, book: &Value, task: &Value, key: &str) -> Result<bool> {
    let tries = task.list("tries");
    let owner = tries.last().map_or("", |each| each.str("who"));
    let number = key.split_once('.').map_or("", |(_, number)| number);
    if !number.is_empty() {
        return Ok(number != tries.len().to_string());
    }
    let who = me(repo.caller, book);
    if !owner.is_empty() && !who.is_empty() {
        return Ok(owner != who);
    }
    if tries.len() > 1 {
        let id = task.id();
        return stop(format!("Task {id} was started again. Use the number in your own instructions, behind `agent task done`. Is it {id} there too? Then stop."));
    }
    Ok(false)
}

/// The caller's running task, marked as alive.
pub(crate) fn mine(repo: &Repo, book: &mut Value, key: &str) -> Result<Value> {
    let task = find(book, key)?;
    let (id, state) = (task.id(), task.str("state"));
    if state != "running" {
        let next = if state == "open" { format!("Start it first: agent task start {id}") } else { "Report that and stop.".into() };
        return stop(format!("Task {id} is {state}, not running. {next}"));
    }
    if not_yours(repo, book, task, key)? {
        return stop(format!("Another worker has task {id} now. Stop here. Your work is on branch agent-work/{id}."));
    }
    let slot = repo.slot(task.text("slot"));
    if !slot.join(".git").exists() {
        return stop(format!("Your copy {} is gone. Make it again: agent task start {id}", text(&slot)));
    }
    let task = find_mut(book, key)?;
    task["seen"] = now().into();
    Ok(task.clone())
}
