//! What has to look real, and what is only for the feel.

use serde_json::Value;

use super::repo::Repo;
use super::{Args, Result};

pub const WANT_PHOTO: &str = "This has to look real, so it needs a real PHOTO of such a thing, not a drawing, a render or our own picture. Search the web for one, close, in daylight, \
of ONE thing, open it, and give its address: --photo URL. A picture that the user sent for it: --like PATH. Flat by nature, as an icon or a map: --flat --like PATH";

pub fn wants_real(book: &Value) -> bool {
    todo!()
}

/// `agent task feel`.
pub fn feel(repo: &Repo, args: &Args) -> Result<()> {
    todo!()
}

pub fn not_to_match(book: &Value, text: &str) -> Result<()> {
    todo!()
}

/// The pictures that this task has to look like. Adds `photos` to the task.
pub fn given(repo: &Repo, book: &Value, task: &mut Value, args: &Args, words: &str) -> Result<Vec<String>> {
    todo!()
}

pub fn proves(book: &Value, task: &Value) -> Result<Vec<i64>> {
    todo!()
}

/// Lines.
pub fn shown(task: &Value) -> Vec<String> {
    todo!()
}
