//! The one builder, which checks and lands finished work.

use serde_json::Value;
use std::path::Path;

use super::repo::Repo;
use super::{Args, Caller, Result};

/// Returns what the last one said if that was cut off.
pub fn start_builder(repo: &Repo) -> Result<String> {
    todo!()
}

/// The words to put before a command so that it lives on when the caller's app closes.
pub fn of_its_own(caller: &Caller, first: bool) -> Vec<String> {
    todo!()
}

pub fn hand_in(repo: &Repo, task: &mut Value, path: &Path, message: &str, left: &[String], live: &[String], look: bool) -> Result<bool> {
    todo!()
}

pub fn start_daily(repo: &Repo) -> Result<()> {
    todo!()
}

/// `agent task daily`.
pub fn daily(repo: &Repo, args: &Args) -> Result<()> {
    todo!()
}

/// `agent task build`.
pub fn build(repo: &Repo, args: &Args) -> Result<()> {
    todo!()
}

/// `agent task wait`.
pub fn wait(repo: &Repo, args: &Args) -> Result<()> {
    todo!()
}
