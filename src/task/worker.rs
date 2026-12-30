//! The commands of a worker.

use serde_json::Value;

use super::repo::Repo;
use super::{Args, Result};

/// Seconds. A worker without any sign of life for this long has lost its task.
pub const SILENT: f64 = 2.0 * 3600.0;

pub fn brief(repo: &Repo, book: &Value, task: &Value) -> Result<String> {
    todo!()
}

/// Whether a `done` was cut off after its work was on main. Writes to the task with this id in `book`.
pub fn landed_unseen(repo: &Repo, book: &mut Value, id: i64) -> Result<bool> {
    todo!()
}

pub fn locked(book: &Value, task: &Value) -> Result<bool> {
    todo!()
}

pub fn still_unsaved(repo: &Repo, live: &[String]) -> String {
    todo!()
}

pub fn start(repo: &Repo, args: &Args) -> Result<()> {
    todo!()
}

pub fn proof(repo: &Repo, args: &Args) -> Result<()> {
    todo!()
}

pub fn done(repo: &Repo, args: &Args) -> Result<()> {
    todo!()
}

pub fn stuck(repo: &Repo, args: &Args) -> Result<()> {
    todo!()
}

pub fn ask(repo: &Repo, args: &Args) -> Result<()> {
    todo!()
}
