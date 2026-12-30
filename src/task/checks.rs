//! The project's check and the proofs.

use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

use super::repo::Repo;
use super::{Caller, Result};

pub const TIMED_OUT: i32 = 124;
/// Seconds. A run that takes this long is not for trying things out.
pub const LONG: f64 = 120.0;
/// A picture's name in a text, whatever the case of the letters. Python's `IMAGE`.
pub const IMAGE: &str = r#"(?i)[^\s'"()<>=\[\]]+\.(?:png|jpe?g|webp|gif|svg)\b"#;

/// Exit code, output and seconds. It runs as `program room only GITDIR COMMAND`.
pub fn run(caller: &Caller, command: &str, cwd: &Path, minutes: f64, log: &Path, key: i64) -> Result<(i32, String, f64)> {
    todo!()
}

pub fn stop_orphan(note: &Path) {
    todo!()
}

pub fn stop_running(repo: &Repo, key: i64) {
    todo!()
}

/// {line: [times seen, {kind: highest number}, the lines as printed]}
pub fn problems(text: &str, cwd: &Path) -> Value {
    todo!()
}

pub fn checking_files(repo: &Repo, files: &[String]) -> Result<Vec<String>> {
    todo!()
}

pub fn rules_changed(repo: &Repo, old: &str, new: &str, files: &[String]) -> Result<bool> {
    todo!()
}

/// None when the change adds no problem that main does not already have, else what it broke. May end with `Later`.
pub fn check(repo: &Repo, task: &Value, files: &[String], cwd: &Path, base: &str) -> Result<Option<String>> {
    todo!()
}

pub fn fingerprint(caller: &Caller, cwd: &Path, unsaved: &[String]) -> Result<String> {
    todo!()
}

pub fn remark(repo: &Repo, task: &Value, text: &str, also: bool) -> Result<()> {
    todo!()
}

pub fn tell_made(repo: &Repo, task: &Value) -> Result<String> {
    todo!()
}

pub fn rewritten(caller: &Caller, cwd: &Path, before: &BTreeSet<String>) -> Result<Vec<String>> {
    todo!()
}

pub fn usual_seconds(repo: &Repo) -> Result<f64> {
    todo!()
}

/// Always an `Err`: the task waits for the repair.
pub fn wait_for_repair(repo: &Repo, task: &Value, fault: &str, text: &str) -> Result<()> {
    todo!()
}

/// Copies of the pictures a text names.
pub fn keep_pictures(repo: &Repo, text: &str, cwd: &Path, label: &str, fresh: &dyn Fn(&Path) -> bool) -> Result<Vec<String>> {
    todo!()
}

/// The last run, {} if none.
pub fn last_proof(repo: &Repo, task: &Value) -> Value {
    todo!()
}

pub fn same_again(repo: &Repo, task: &Value, cwd: &Path) -> Result<Value> {
    todo!()
}

/// Run the proof: {code, text, pictures}. `cut`: seconds, 0 for none. Opens the list, so not inside `change`.
pub fn take_proof(repo: &Repo, task: &Value, cwd: &Path, label: &str, again: bool, cut: f64) -> Result<Value> {
    todo!()
}
