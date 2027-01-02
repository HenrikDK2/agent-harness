//! A new conversation is told once what is open in the project, so that it need not go looking for it. After an app
//! shortened the conversation, the agent is told once more who it is here. What the app keeps by itself, as
//! the rules in its own file, is not said again. Claude starts the session anew for this (`source: compact`). Codex and
//! Google's app write an item into the transcript, which their hooks that are there already find: Codex's before a tool
//! call, so that no other hook has to be trusted, and Google's before a call of its model.

use super::project::{caches, real, sha1};
use super::{join, path, speaker};
use crate::json::{self, Value};
use crate::room::NOTES;
use agent_base::provider::Provider;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// How a line of a transcript begins that says so, and what stands near its beginning. The line itself can be hundreds of
/// kilobytes: Codex writes all that it keeps of the conversation into it.
type Marker = (&'static [u8], &'static [u8]);
const CODEX: Marker = (b"{\"timestamp\":", b"\"type\":\"compacted\",\"payload\":");
const GOOGLE: Marker = (b"{\"step_index\":", b"\"type\":\"CHECKPOINT\"");
const NEAR: usize = 200;
/// As much of the end of a transcript as is looked through when it is first seen, and as much new text at the most later.
const FIRST: u64 = 4 << 20;
const MOST: u64 = 16 << 20;

/// What Codex has to hear with the answer to this call, and the note that says it was said.
static PENDING: Mutex<Option<(String, PathBuf)>> = Mutex::new(None);

/// What to say where the transcript holds such a line that got no answer yet, and the note to make once it is said. Only
/// what is new since the last look is read.
fn unanswered(transcript: &Path, (head, mark): Marker, folder: &Path) -> Option<(String, PathBuf)> {
    let mut file = fs::File::open(transcript).ok()?;
    let length = file.metadata().ok()?.len();
    let name: String = sha1(transcript.as_os_str().as_encoded_bytes()).iter().map(|word| format!("{word:08x}")).collect();
    let notes = join(&real(&caches()), &format!("{NOTES}/shortened"));
    let seen = join(&notes, &name);
    let held = fs::read_to_string(&seen).ok().and_then(|held| held.parse::<u64>().ok()).filter(|&held| held <= length);
    let start = held.unwrap_or_else(|| length.saturating_sub(FIRST)).max(length.saturating_sub(MOST));
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut new = Vec::new();
    file.take(length - start).read_to_end(&mut new).ok()?;
    let line_of = |at: usize| new[..at].iter().rposition(|&c| c == b'\n').map_or(0, |end| end + 1);
    let found = memchr::memmem::rfind_iter(&new, mark).map(|at| (at, line_of(at))).find(|&(at, line)| at - line < NEAR && new[line..].starts_with(head));
    // Up to the last whole line: one that is still being written is looked at again.
    let whole = start + new.iter().rposition(|&c| c == b'\n').map_or(0, |end| end + 1) as u64;
    let look = || {
        let _ = fs::create_dir_all(&notes);
        let _ = fs::write(&seen, whole.to_string());
    };
    let Some((_, line)) = found else {
        look();
        return None;
    };
    let answered = join(&notes, &format!("{name}.{}", start + line as u64));
    let text = if answered.exists() { None } else { crate::task::again(folder) };
    let Some(text) = text else {
        look();
        return None;
    };
    let _ = fs::create_dir_all(&notes);
    Some((text, answered))
}

/// One call may say it: of those made side by side, the one that makes the note first.
fn claim(note: &Path) -> bool {
    fs::OpenOptions::new().write(true).create_new(true).open(note).is_ok()
}

/// Codex, before a tool call: what it has to hear is held until the call is answered. A helper of its own has no tasks.
pub(super) fn before_a_call(input: &[u8]) {
    if memchr::memmem::find(input, b"\"turn_id\"").is_none() {
        return;
    }
    let Some(said) = json::parse(input).filter(|said| matches!(said, Value::Obj(_))) else { return };
    if speaker(&said) != Provider::Codex || said.get("agent_id").is_some_and(Value::truthy) {
        return;
    }
    let Some(transcript) = said.get("transcript_path").and_then(Value::str).filter(|file| !file.is_empty()).map(path) else { return };
    let Some(folder) = said.get("cwd").and_then(Value::str).map(path).or_else(|| std::env::current_dir().ok()) else { return };
    // Its first call may ask for the same.
    let asks = memchr::memmem::find(input, b"agent task").is_some();
    let told = unanswered(&transcript, CODEX, &folder).or_else(|| first(transcript.as_os_str().as_encoded_bytes(), &folder, asks));
    *PENDING.lock().unwrap_or_else(|held| held.into_inner()) = told;
}

/// What a conversation hears that was not seen here before, and the note to make once it is said.
fn first(conversation: &[u8], folder: &Path, knows: bool) -> Option<(String, PathBuf)> {
    let notes = join(&real(&caches()), &format!("{NOTES}/begun"));
    let note = join(&notes, &sha1(conversation).iter().map(|word| format!("{word:08x}")).collect::<String>());
    if note.exists() {
        return None;
    }
    let _ = fs::create_dir_all(&notes);
    let text = if knows { None } else { crate::task::begin(folder) };
    if text.is_none() {
        let _ = fs::write(&note, "");
    }
    Some((text?, note))
}

fn taken() -> Option<String> {
    let (text, note) = PENDING.lock().unwrap_or_else(|held| held.into_inner()).take()?;
    claim(&note).then_some(text)
}

/// The guard's own answer to the call, with what there is to hear in it.
pub(super) fn with(answer: &[u8]) -> Option<Vec<u8>> {
    PENDING.lock().unwrap_or_else(|held| held.into_inner()).as_ref()?;
    let mut answer = json::parse(answer)?;
    let mut output = answer.get("hookSpecificOutput")?.clone();
    output.set("additionalContext", Value::text(taken()?));
    answer.set("hookSpecificOutput", output);
    Some(json::dump(&answer, false))
}

/// Where nothing else answered the call: the words alone, which decide nothing about it.
pub(super) fn say() {
    if let Some(text) = taken() {
        let output = Value::object([("hookEventName", Value::text("PreToolUse")), ("additionalContext", Value::text(text))]);
        println!("{}", String::from_utf8_lossy(&json::dump(&Value::object([("hookSpecificOutput", output)]), false)));
    }
}

/// The answer to a session that starts, or nothing where this is another event.
pub(super) fn started(input: &[u8]) -> Option<i32> {
    memchr::memmem::find(input, b"\"SessionStart\"")?;
    let said = json::parse(input).filter(|said| matches!(said, Value::Obj(_)))?;
    if said.get("hook_event_name").and_then(Value::str) != Some(b"SessionStart") {
        return None;
    }
    let folder = said.get("cwd").and_then(Value::str).map(path).or_else(|| std::env::current_dir().ok())?;
    if said.get("agent_id").is_none() {
        let text = match said.get("source").and_then(Value::str) {
            Some(b"compact") => crate::task::again(&folder),
            Some(b"startup" | b"clear") => crate::task::begin(&folder),
            _ => None,
        };
        if let Some(text) = text {
            let output = Value::object([("hookEventName", Value::text("SessionStart")), ("additionalContext", Value::text(text))]);
            println!("{}", String::from_utf8_lossy(&json::dump(&Value::object([("hookSpecificOutput", output)]), false)));
        }
    }
    Some(0)
}

/// Google's app, before a call of its model. A helper of its own has no tasks.
pub(super) fn checkpoint(said: &Value, folder: &Path) -> Option<String> {
    let conversation = said.get("conversationId")?.str()?;
    if said.get("rootConversationId").and_then(Value::str).is_some_and(|root| !root.is_empty() && root != conversation) {
        return None;
    }
    let (text, note) = unanswered(&path(said.get("transcriptPath")?.str()?), GOOGLE, folder).or_else(|| first(conversation, folder, false))?;
    claim(&note).then_some(text)
}
