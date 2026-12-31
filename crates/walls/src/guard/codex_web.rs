//! Codex's web tool inside `exec` reaches the hook under names of its own. It is the same act as Claude's WebSearch, so the
//! same rule holds for it.

use crate::json::Value;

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
