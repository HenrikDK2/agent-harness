//! Codex's web tool inside `exec` reaches the hook under names of its own. It is the same act as Claude's WebSearch, so the
//! same rule holds for it. Seen calls are counted, one byte each, which `agent usage rounds` reads: that is the proof that
//! the hook gets them.

use super::project::{caches, real};
use super::join;
use crate::json::{self, Value};
use crate::room::NOTES;
use std::io::Write;

const NAMES: [&str; 3] = ["webrun", "web__run", "web.run"];
/// The words that tell a call of it apart before it is read.
pub(super) const QUOTED: [&str; 3] = ["\"webrun\"", "\"web__run\"", "\"web.run\""];

/// The call with the name that the rules know.
pub(super) fn named(mut given: Value) -> Value {
    if given.get("tool_name").and_then(Value::str).is_some_and(|name| NAMES.iter().any(|each| name == each.as_bytes())) {
        given.set("tool_name", Value::text("WebSearch"));
    }
    given
}

pub(super) fn count(input: &[u8]) {
    if !QUOTED.iter().any(|each| memchr::memmem::find(input, each.as_bytes()).is_some()) {
        return;
    }
    let name = json::parse(input).and_then(|said| said.get("tool_name").and_then(Value::str).map(<[u8]>::to_vec));
    if !name.is_some_and(|name| NAMES.iter().any(|each| name == each.as_bytes())) {
        return;
    }
    let folder = join(&real(&caches()), NOTES);
    let _ = std::fs::create_dir_all(&folder);
    if let Ok(mut file) = std::fs::OpenOptions::new().append(true).create(true).open(join(&folder, "web-seen-codex")) {
        let _ = file.write_all(b".");
    }
}
