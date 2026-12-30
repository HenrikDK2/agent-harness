//! The workers' copies of the code and their branches.

use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::repo::Repo;
use super::{Caller, Result};

/// The last lines, indented. 12 where Python says nothing.
pub fn tail(text: &str, lines: usize) -> String {
    todo!()
}

pub fn unused(caller: &Caller, name: &str, cwd: &Path) -> Result<String> {
    todo!()
}

pub fn within(caller: &Caller, commit: &str, tip: &str, path: &Path) -> Result<bool> {
    todo!()
}

pub fn origin(caller: &Caller, task: &Value, path: &Path, main: &str) -> Result<String> {
    todo!()
}

pub fn conflicts(caller: &Caller, path: &Path) -> Result<Vec<String>> {
    todo!()
}

pub fn unfinished(caller: &Caller, path: &Path) -> Result<String> {
    todo!()
}

pub fn behind_link(folder: &Path, name: &str) -> bool {
    todo!()
}

/// Python's `with with_live_files(repo, path, files):` runs `what` inside.
pub fn with_live_files<T>(repo: &Repo, path: &Path, files: &[String], what: impl FnOnce() -> Result<T>) -> Result<T> {
    todo!()
}

pub fn tidy(caller: &Caller, path: &Path) -> Result<()> {
    todo!()
}

pub fn ignored(caller: &Caller, path: &Path) -> Result<Vec<String>> {
    todo!()
}

pub fn prepare(repo: &Repo, path: &Path, revision: &str, keep: bool) -> Result<()> {
    todo!()
}

pub fn remove(file: &Path) {
    todo!()
}

pub fn submodules(caller: &Caller, path: &Path) -> Result<Vec<String>> {
    todo!()
}

/// (submodule, name) of each new file inside one.
pub fn inside_submodules(caller: &Caller, path: &Path) -> Result<BTreeSet<(String, String)>> {
    todo!()
}

pub fn hide(caller: &Caller, path: &Path, files: &BTreeSet<(String, String)>) -> Result<()> {
    todo!()
}

/// Where the files are now.
pub fn set_apart(repo: &Repo, task: &Value, path: &Path, files: &[String]) -> Result<PathBuf> {
    todo!()
}

pub fn fresh_submodules(repo: &Repo, path: &Path, must: bool) -> Result<()> {
    todo!()
}

pub fn settle(repo: &Repo, task: &Value, clean: bool, same: bool) -> Result<()> {
    todo!()
}

/// With `strict` it may open the list itself, so then not inside `change`.
pub fn own_branch(repo: &Repo, task: &Value, path: &Path, strict: bool) -> Result<()> {
    todo!()
}

pub fn release(repo: &Repo, task: &mut Value) -> Result<()> {
    todo!()
}

/// `more` is an object with the task's other new fields.
pub fn put_back(repo: &Repo, book: &mut Value, was: &Value, state: &str, needs: Option<i64>, more: Value) -> Result<()> {
    todo!()
}

pub fn last_sign(repo: &Repo, task: &Value) -> Result<f64> {
    todo!()
}

pub fn marked(path: &Path, files: &[String]) -> Vec<String> {
    todo!()
}
