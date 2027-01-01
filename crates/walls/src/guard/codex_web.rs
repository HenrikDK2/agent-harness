//! Codex's tools that reach the hook under names of their own. Its web tool is the same act as Claude's WebSearch, so the
//! same rule holds for it. The one that starts a helper has the name of its group before it, such as
//! `collaboration.spawn_agent`, written in ways that differ between versions.

use crate::json::Value;

const NAMES: [&str; 3] = ["webrun", "web__run", "web.run"];
/// The words that tell a call of it apart before it is read.
pub(super) const QUOTED: [&str; 3] = ["\"webrun\"", "\"web__run\"", "\"web.run\""];

/// With this every name of the tool that starts a helper ends.
pub(super) const SPAWN: &[u8] = b"spawn_agent";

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
    // One of an MCP server is not Codex's own.
    if given.get("tool_name").and_then(Value::str).is_some_and(|name| name.len() > SPAWN.len() && name.ends_with(SPAWN) && !name.starts_with(b"mcp__")) {
        given.set("tool_name", Value::text("spawn_agent"));
    }
    given
}
