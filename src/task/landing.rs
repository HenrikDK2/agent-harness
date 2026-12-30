//! Bringing finished work to main.

use serde_json::{Map, Value};
use std::path::Path;
use std::process::Output;

use super::repo::Repo;
use super::{Caller, Result};

/// {name: [mode, object]} of the files as they are now, stored in git.
pub fn blobs(caller: &Caller, folder: &Path, files: &[String]) -> Result<Map<String, Value>> {
    todo!()
}

pub fn live_edits(repo: &Repo) -> Result<Map<String, Value>> {
    todo!()
}

pub fn live_files(repo: &Repo, task: &mut Value, given: &[String], resumed: bool) -> Result<Vec<String>> {
    todo!()
}

pub fn unnamed(repo: &Repo, task: &Value, live: &[String]) -> Result<Vec<String>> {
    todo!()
}

pub fn take_live(repo: &Repo, task: &Value, path: &Path, message: &str, live: &[String]) -> Result<bool> {
    todo!()
}

pub fn commit_copy(repo: &Repo, task: &mut Value, path: &Path, message: &str) -> Result<()> {
    todo!()
}

pub fn bring_in_main(repo: &Repo, task: &mut Value, path: &Path, base: &str) -> Result<()> {
    todo!()
}

/// The proof's result (null: none), once the change is on main.
pub fn land(repo: &Repo, task: &mut Value, path: &Path, message: &str, live: &[String]) -> Result<Value> {
    todo!()
}

pub fn still_checked(repo: &Repo, path: &Path, checked: &Value, base: &str, files: &[String], now: &Value) -> Result<bool> {
    todo!()
}

pub fn changed_files(repo: &Repo, path: &Path, base: &str) -> Result<Vec<String>> {
    todo!()
}

/// `task.get("passed") and task["proof"] and task.get("after")`: the `after`, when all three are there.
pub fn judged(task: &Value) -> Option<&Value> {
    todo!()
}

pub fn heard(repo: &Repo, task: &Value) -> Result<String> {
    todo!()
}

pub fn forward(repo: &Repo, path: &Path, commit: &str, base: &str, ready: &[String]) -> Result<Output> {
    todo!()
}

/// The commits of this task on main, oldest first.
pub fn landed(repo: &Repo, task: &Value, since: Option<f64>) -> Result<Vec<String>> {
    todo!()
}

pub fn finish(repo: &Repo, was: &Value, path: &Path, message: &str, shown: &Value, left: Option<&[String]>, head: &str) -> Result<()> {
    todo!()
}

/// File names that must be saved first, and what git is still busy with.
pub fn in_the_way(repo: &Repo, files: &[String]) -> Result<(Vec<String>, String)> {
    todo!()
}

pub fn saved(caller: &Caller, path: &Path, name: &str) -> Result<[String; 2]> {
    todo!()
}
