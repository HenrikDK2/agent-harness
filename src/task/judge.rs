//! The command of a judge.

use serde_json::Value;

use super::repo::Repo;
use super::{Args, Result};

pub fn judge(repo: &Repo, args: &Args) -> Result<()> {
    todo!()
}

/// What a judge gets to see of a task.
pub fn evidence(task: &Value) -> String {
    todo!()
}
