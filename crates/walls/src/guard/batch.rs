//! Each call of a model reads the whole conversation again. One that looks something up, then the next thing, and so on,
//! one call at a time, is told once that lookups go together. Its call is never refused for this.

use super::project::{caches, real, sha1};
use super::{join, translate, Call};
use crate::json::{self, Value};
use crate::room::NOTES;
use agent_base::provider::Provider;
use std::fs;
use std::sync::Mutex;
use std::time::Duration;

/// Single lookups one after another before the word. Set from recorded sessions, see `agent usage rounds`.
pub const STRETCH: u32 = 2;
/// Calls closer than this were made side by side.
const SIDE_BY_SIDE: Duration = Duration::from_millis(1500);
const LATER: Duration = Duration::from_secs(30 * 60);
const WORD: &str = "Lookups that do not need each other go together, as one command in one step: `agent find REGEX PATH; agent outline FILE; agent read FILE:A-B`.";

/// The word to say with the answer to this call.
static PENDING: Mutex<Option<&'static str>> = Mutex::new(None);

/// How close a look a command takes, where it is one lookup and nothing else: files, find, outline, read.
pub fn lookup(command: &str) -> Option<u8> {
    let mut found = None;
    for (piped, part) in parts(command) {
        let mut words = part.split_whitespace();
        let Some(program) = words.next() else { continue };
        // What only says where, or cuts an answer down, is no step of its own.
        if matches!(program, "cd" | "echo") || piped && matches!(program, "head" | "tail" | "awk" | "sed" | "wc" | "sort" | "uniq" | "cut") {
            continue;
        }
        if program != "agent" && !program.ends_with("/agent") || found.is_some() {
            return None;
        }
        let sort = words.next();
        found = Some(["files", "find", "outline", "read"].iter().position(|each| Some(*each) == sort)? as u8);
    }
    found
}

/// The commands of a line, each with whether it reads what the one before it prints.
fn parts(command: &str) -> Vec<(bool, &str)> {
    let (mut quote, mut escaped, mut before) = (' ', false, ' ');
    let (mut found, mut start, mut piped) = (Vec::new(), 0, false);
    for (at, c) in command.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quote != '\'' => escaped = true,
            '\'' | '"' if quote == ' ' => quote = c,
            c if c == quote => quote = ' ',
            // `2>&1` and `&>` send output elsewhere and part nothing.
            '&' if before == '>' || command[at + 1..].starts_with('>') => {}
            ';' | '&' | '|' | '\n' if quote == ' ' => {
                found.push((piped, &command[start..at]));
                piped = c == '|' && before != '|' && !command[at + 1..].starts_with('|');
                start = at + 1;
            }
            _ => {}
        }
        // Between the two of `&&` and `||` stands nothing.
        before = c;
    }
    found.push((piped, &command[start..]));
    found
}

/// The stretch so far, after one more single lookup. A closer look than the one before needs what that one answered, so it
/// starts anew; a word once said stays said until the stretch is over.
pub fn step(held: Option<(u32, u8, bool)>, rank: u8) -> (u32, u8, bool) {
    match held {
        Some((count, before, told)) => (if rank > before { 1 } else { count + 1 }, rank, told),
        None => (1, rank, false),
    }
}

/// Every call of every agent passes here: a lookup counts, any other call ends the stretch.
pub(super) fn watch(input: &[u8]) {
    let Some(said) = json::parse(input).filter(|said| matches!(said, Value::Obj(_))) else { return };
    let Some(Call { given, app }) = translate(said) else { return };
    let text = |from: &Value, key: &str| from.get(key).and_then(Value::str).map(|text| String::from_utf8_lossy(text).into_owned());
    let session = text(&given, "transcript_path").filter(|_| app == Provider::Codex).or_else(|| text(&given, "session_id"));
    let Some(session) = session else { return };
    let note = note(&session, &text(&given, "agent_id").unwrap_or_default());
    let command = given.get("tool_input").filter(|_| text(&given, "tool_name").as_deref() == Some("Bash")).and_then(|what| text(what, "command"));
    let Some(rank) = command.and_then(|command| lookup(&command)) else {
        let _ = fs::remove_file(note);
        return;
    };
    let age = fs::metadata(&note).and_then(|found| found.modified()).ok().map(|at| at.elapsed().unwrap_or_default());
    let held = fs::read_to_string(&note).ok().filter(|_| age.is_some_and(|age| age < LATER)).and_then(|held| {
        let mut held = held.split(' ').map(|word| word.parse::<u32>().ok());
        Some((held.next()??, held.next()?? as u8, held.next()??))
    });
    // One that makes them side by side needs no word.
    let beside = age.is_some_and(|age| age <= SIDE_BY_SIDE);
    let (count, rank, told) = if beside { (0, rank, false) } else { step(held.map(|(count, rank, told)| (count, rank, told > 0)), rank) };
    let mut told = held.filter(|_| told).map_or(0, |held| held.2);
    if count >= STRETCH && told == 0 {
        // Antigravity hears it before the next call of its model, see `owed`.
        told = if app == Provider::Google { OWED } else { SAID };
        if told == SAID {
            *PENDING.lock().unwrap_or_else(|held| held.into_inner()) = Some(WORD);
        }
    }
    let _ = note.parent().map(fs::create_dir_all);
    let _ = fs::write(&note, format!("{} {rank} {told}", count.min(STRETCH)));
}

const SAID: u32 = 1;
const OWED: u32 = 2;

/// The word that Google's app still has to hear, once.
pub(super) fn owed(session: &str, agent: &str) -> Option<&'static str> {
    let note = note(session, agent);
    let held = fs::read_to_string(&note).ok()?;
    let start = held.strip_suffix(&format!(" {OWED}"))?;
    fs::write(&note, format!("{start} {SAID}")).ok()?;
    Some(WORD)
}

fn note(session: &str, agent: &str) -> std::path::PathBuf {
    let name: String = sha1(format!("{session} {agent}").as_bytes()).iter().map(|word| format!("{word:08x}")).collect();
    join(&real(&caches()), &format!("{NOTES}/batch/{name}"))
}

/// Taken by what answers the call, so it is said once.
pub(super) fn word() -> Option<&'static str> {
    PENDING.lock().unwrap_or_else(|held| held.into_inner()).take()
}

/// Where nothing else answered the call of Claude or Codex: the word alone, which decides nothing about the call.
pub(super) fn say() {
    if let Some(word) = word() {
        let output = Value::object([("hookEventName", Value::text("PreToolUse")), ("additionalContext", Value::text(word))]);
        println!("{}", String::from_utf8_lossy(&json::dump(&Value::object([("hookSpecificOutput", output)]), false)));
    }
}
