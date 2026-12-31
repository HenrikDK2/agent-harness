//! After an app shortened the conversation, the agent is told once more who it is here. What the app keeps by itself, as
//! the rules in its own file, is not said again. Claude and Codex start the session anew for this (`source: compact`);
//! Google's app writes a CHECKPOINT step into the transcript, which its hook before each call of the model sees.

use super::project::{caches, real, sha1};
use super::{join, path};
use crate::json::{self, Value};
use crate::room::NOTES;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// As much of the end of a transcript as is looked through.
const TAIL: u64 = 128 * 1024;

/// The answer to a session that starts, or nothing where this is another event.
pub(super) fn started(input: &[u8]) -> Option<i32> {
    memchr::memmem::find(input, b"\"SessionStart\"")?;
    let said = json::parse(input).filter(|said| matches!(said, Value::Obj(_)))?;
    if said.get("hook_event_name").and_then(Value::str) != Some(b"SessionStart") {
        return None;
    }
    let folder = said.get("cwd").and_then(Value::str).map(path).or_else(|| std::env::current_dir().ok())?;
    if said.get("source").and_then(Value::str) == Some(b"compact") && said.get("agent_id").is_none() {
        if let Some(text) = crate::task::again(&folder) {
            let output = Value::object([("hookEventName", Value::text("SessionStart")), ("additionalContext", Value::text(text))]);
            println!("{}", String::from_utf8_lossy(&json::dump(&Value::object([("hookSpecificOutput", output)]), false)));
        }
    }
    Some(0)
}

/// Google's app, before a call of its model: the text, where the transcript holds a CHECKPOINT not answered yet.
pub(super) fn checkpoint(said: &Value, folder: &Path) -> Option<String> {
    let conversation = said.get("conversationId")?.str()?;
    // A helper of its own has no tasks.
    if said.get("rootConversationId").and_then(Value::str).is_some_and(|root| !root.is_empty() && root != conversation) {
        return None;
    }
    let mut file = fs::File::open(path(said.get("transcriptPath")?.str()?)).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(TAIL))).ok()?;
    let mut tail = Vec::new();
    file.take(TAIL).read_to_end(&mut tail).ok()?;
    let at = memchr::memmem::rfind(&tail, b"\"type\":\"CHECKPOINT\"")?;
    let line = &tail[tail[..at].iter().rposition(|&c| c == b'\n').map_or(0, |end| end + 1)..at];
    let step = &line[memchr::memmem::find(line, b"\"step_index\":")? + 13..];
    let step = &step[..step.iter().take_while(|c| c.is_ascii_digit()).count()];
    let name: String = sha1(conversation).iter().map(|word| format!("{word:08x}")).collect();
    let note = join(&real(&caches()), &format!("{NOTES}/checkpoints/{name}"));
    if fs::read(&note).is_ok_and(|held| held == step) {
        return None;
    }
    let _ = note.parent().map(fs::create_dir_all);
    fs::write(&note, step).ok()?;
    crate::task::again(folder)
}
