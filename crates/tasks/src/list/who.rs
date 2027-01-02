//! Which provider, model and effort the agent that asks runs on.

use agent_base::provider::Provider;
use std::fs;

use crate::repo::{model, notes};
use crate::Caller;

/// The provider of the agent that runs this. Claude Code hands its own variables on to what it starts, so the others' go first.
pub(crate) fn mine(caller: &Caller) -> Provider {
    let own = [Provider::Codex, Provider::Google].into_iter().find(|app| !caller.var(app.session_var()).is_empty());
    own.or_else(|| Provider::of_model(caller.var("AGENT_MODEL"))).unwrap_or(Provider::Claude)
}

/// The model and effort this agent runs on, "" where nobody can know.
pub(crate) fn ran_on(caller: &Caller) -> (String, String) {
    // Google's app names no model in its file: its hook is told it.
    let google = !caller.var(Provider::Google.session_var()).is_empty();
    let Some(file) = notes(caller).into_iter().next().filter(|_| !google) else {
        // Antigravity hands its hook one word for both, NAME-LEVEL, and the guard passes it on.
        let named = caller.var("AGENT_MODEL");
        return match named.rsplit_once('-') {
            Some((name, level)) if ["minimal", "low", "medium", "high", "xhigh"].contains(&level) => (name.into(), level.into()),
            _ => (named.into(), String::new()),
        };
    };
    let codex = caller.var(Provider::Codex.session_var());
    let effort = if !codex.is_empty() && file.file_name().is_some_and(|name| name.to_string_lossy().contains(codex)) {
        turn_effort(&fs::read(&file).unwrap_or_default())
    } else {
        Provider::Claude.effort_var().map_or("", |name| caller.var(name)).into()
    };
    (model(caller), effort)
}

/// Codex writes the effort of every turn into the session's file.
fn turn_effort(said: &[u8]) -> String {
    let Some(at) = memchr::memmem::rfind(said, br#""type":"turn_context""#) else { return String::new() };
    let line = &said[at..];
    let line = &line[..memchr::memchr(b'\n', line).unwrap_or(line.len())];
    let mark = br#""effort":""#;
    let Some(found) = memchr::memmem::find(line, mark) else { return String::new() };
    let rest = &line[found + mark.len()..];
    String::from_utf8_lossy(&rest[..memchr::memchr(b'"', rest).unwrap_or(0)]).into_owned()
}
