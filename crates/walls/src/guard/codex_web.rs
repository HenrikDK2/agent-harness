//! Codex's web tool inside `exec` reaches the hook under names of its own. It is the same act as Claude's WebSearch, so the
//! same rule holds for it.

use crate::json::Value;

const NAMES: [&str; 3] = ["webrun", "web__run", "web.run"];
/// The words that tell a call of it apart before it is read.
pub(super) const QUOTED: [&str; 3] = ["\"webrun\"", "\"web__run\"", "\"web.run\""];

/// Whether the call asks for a search, and not only for pages that are known. The app may hand it over as text.
pub(super) fn searches(what: &Value) -> bool {
    match what.str() {
        Some(text) => memchr::memmem::find(text, b"search_query").is_some(),
        None => what.get("search_query").is_some_and(Value::truthy),
    }
}

/// The call with the name that the rules know.
pub(super) fn named(mut given: Value) -> Value {
    if given.get("tool_name").and_then(Value::str).is_some_and(|name| NAMES.iter().any(|each| name == each.as_bytes())) {
        given.set("tool_name", Value::text("WebSearch"));
    }
    given
}
