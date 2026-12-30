//! Long texts that are the same each time are printed once. They come again when the app of this agent has
//! compacted its session since, or keeps no session file.

use memchr::memmem;
use serde_json::{json, Map, Value};
use std::io;
use std::path::{Path, PathBuf};

use super::repo::{notes, now, text, Fields};
use super::spent::{entry, written_since};
use super::Caller;

/// The sessions whose texts the list remembers.
const KEPT: usize = 40;

/// The session file of this very agent. None for an app that keeps none.
fn own(caller: &Caller) -> Option<PathBuf> {
    let main = caller.var("AGENT_ID").is_empty();
    // Without an ID of its own, the files of an agent's helpers are not its own.
    notes(caller).into_iter().find(|file| !main || !file.parent().is_some_and(|folder| folder.ends_with("subagents")))
}

/// Whether the app compacted the session after this time. Only what was written since then is read.
fn compacted(file: &Path, since: f64) -> io::Result<bool> {
    let data = written_since(file, since)?;
    let word = memmem::Finder::new("compact");
    let found = data
        .split(|&c| c == b'\n')
        .filter(|line| word.find(line).is_some())
        .filter_map(entry)
        .any(|(at, entry)| at >= since && (entry.str("type") == "compacted" || entry.str("subtype") == "compact_boundary"));
    Ok(found)
}

fn still(file: &Path, book: &Value, name: &str) -> bool {
    book["printed"][text(file)][name].as_f64().is_some_and(|at| !compacted(file, at).unwrap_or(true))
}

/// Whether this agent still has the text of this name from before.
pub(crate) fn has(caller: &Caller, book: &Value, name: &str) -> bool {
    own(caller).is_some_and(|file| still(&file, book, name))
}

/// The same, and notes that it has it from now on, as the caller prints it if not. The next look starts from here.
pub(crate) fn had(caller: &Caller, book: &mut Value, name: &str) -> bool {
    let Some(file) = own(caller) else { return false };
    let held = still(&file, book, name);
    if !book["printed"].is_object() {
        book["printed"] = json!({});
    }
    if let Some(sessions) = book["printed"].as_object_mut() {
        let key = text(&file);
        let mut names = sessions.shift_remove(&key).unwrap_or_else(|| Value::Object(Map::new()));
        names[name] = now().into();
        sessions.insert(key, names);
        let old: Vec<String> = sessions.keys().take(sessions.len().saturating_sub(KEPT)).cloned().collect();
        for each in old {
            sessions.shift_remove(&each);
        }
    }
    held
}
