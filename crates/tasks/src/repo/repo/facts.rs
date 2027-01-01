//! Names that are any bytes, a task's fields, times, and who is asking.

use serde_json::{json, Value};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use crate::{stop, Caller, Result};
use agent_base::provider::{Provider, ALL};
use super::*;

// ---------------------------------------------------------------- names
// A file name is any bytes. Here it is a `String`: a byte that is not UTF-8 is a character of its own
// (Python's surrogate \udcXX, which Rust cannot hold, moved up to U+10FFXX). `decode` where names come in,
// `os` or `path` where they go out. The list on disk has Python's form.

pub(super) const ESCAPED: u32 = 0x10FF00;

pub(super) fn escaped(c: char) -> Option<u8> {
    let at = (c as u32).checked_sub(ESCAPED)?;
    (0x80..=0xFF).contains(&at).then_some(at as u8)
}

/// Bytes from git, the disk, the command line or the environment, as text.
pub fn decode(bytes: &[u8]) -> String {
    let byte = |b: u8| char::from_u32(ESCAPED + u32::from(b)).unwrap_or('?');
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            // One that looks like an escaped byte is taken apart too, so that the way back is exact.
            match escaped(c) {
                Some(_) => text.extend(c.encode_utf8(&mut [0; 4]).bytes().map(byte)),
                None => text.push(c),
            }
        }
        text.extend(chunk.invalid().iter().map(|&b| byte(b)));
    }
    text
}

/// The bytes again, for a program's argument or a file's name.
pub fn os(text: &str) -> OsString {
    let mut bytes = Vec::with_capacity(text.len());
    for c in text.chars() {
        match escaped(c) {
            Some(b) => bytes.push(b),
            None => bytes.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    OsString::from_vec(bytes)
}

/// A name as a path. Use it for every name from the list or from git: `folder.join(path(name))`.
pub fn path(name: &str) -> PathBuf {
    PathBuf::from(os(name))
}

/// A path as text.
pub fn text(path: &Path) -> String {
    decode(path.as_os_str().as_bytes())
}

/// What is printed: an escaped byte reads `\udcff`, as Python prints it.
pub fn shown(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.chars().any(|c| escaped(c).is_some()) {
        return text.into();
    }
    text.chars().map(|c| escaped(c).map_or_else(|| c.to_string(), |b| format!("\\udc{b:02x}"))).collect::<String>().into()
}
pub const DAY: f64 = 24.0 * 3600.0;

pub use agent_base::models::{dearest, never};

/// Reading a task or the list. A missing field reads as empty.
pub trait Fields {
    fn str(&self, key: &str) -> &str;
    fn int(&self, key: &str) -> i64;
    fn num(&self, key: &str) -> f64;
    /// As Python sees it: there, and not null, false, 0, "", [] or {}.
    fn is(&self, key: &str) -> bool;
    fn list(&self, key: &str) -> &[Value];
    fn strs(&self, key: &str) -> Vec<&str>;
    /// A number or word as text without quotes, such as `slot` (3 or "build").
    fn text(&self, key: &str) -> String;
    fn id(&self) -> i64 {
        self.int("id")
    }
    /// The list at `key`, made when missing. For `append`.
    fn list_mut(&mut self, key: &str) -> &mut Vec<Value>;
}

impl Fields for Value {
    fn str(&self, key: &str) -> &str {
        self.get(key).and_then(Value::as_str).unwrap_or("")
    }
    fn int(&self, key: &str) -> i64 {
        self.get(key).and_then(|value| value.as_i64().or_else(|| value.as_f64().map(|number| number as i64))).unwrap_or(0)
    }
    fn num(&self, key: &str) -> f64 {
        self.get(key).and_then(Value::as_f64).unwrap_or(0.0)
    }
    fn is(&self, key: &str) -> bool {
        match self.get(key) {
            None | Some(Value::Null) => false,
            Some(Value::Bool(it)) => *it,
            Some(Value::Number(it)) => it.as_f64() != Some(0.0),
            Some(Value::String(it)) => !it.is_empty(),
            Some(Value::Array(it)) => !it.is_empty(),
            Some(Value::Object(it)) => !it.is_empty(),
        }
    }
    fn list(&self, key: &str) -> &[Value] {
        self.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
    }
    fn strs(&self, key: &str) -> Vec<&str> {
        self.list(key).iter().filter_map(Value::as_str).collect()
    }
    fn text(&self, key: &str) -> String {
        match self.get(key) {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(it)) => it.clone(),
            Some(other) => other.to_string(),
        }
    }
    fn list_mut(&mut self, key: &str) -> &mut Vec<Value> {
        let value = &mut self[key];
        if !value.is_array() {
            *value = json!([]);
        }
        match value {
            Value::Array(list) => list,
            _ => unreachable!(),
        }
    }
}

/// In hex, as `hashlib.sha1(..).hexdigest()`.
pub fn sha1(data: &[u8]) -> String {
    sha1_smol::Sha1::from(data).digest().to_string()
}

/// When a process began, in seconds since 1970. None when it has ended.
pub fn began(pid: i32) -> Option<i64> {
    // What `ps` computes: the time of the boot, and the ticks from there to the start.
    let stat = fs::read(format!("/proc/{pid}/stat")).ok()?;
    let stat = String::from_utf8_lossy(&stat);
    let fields: Vec<&str> = stat.rsplit_once(')').map_or("", |(_, rest)| rest).split_ascii_whitespace().collect();
    // Z: ended, but the program that started it did not look yet.
    let (&state, ticks) = (fields.first()?, fields.get(19)?.parse::<i64>().ok()?);
    let boot = fs::read_to_string("/proc/stat").ok().and_then(|all| all.lines().find_map(|line| line.strip_prefix("btime ")?.trim().parse::<i64>().ok()));
    (!state.starts_with('Z')).then_some(boot? + ticks / unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as i64)
}

/// The same in the words of `ps -o lstart=` in UTC. Empty when it has ended.
pub fn started(pid: i32) -> String {
    let Some(at) = began(pid) else { return String::new() };
    let (days, seconds) = (at.div_euclid(86400), at.rem_euclid(86400));
    let (year, month, day) = civil(days);
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][days.rem_euclid(7) as usize];
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(month - 1) as usize];
    format!("{weekday} {month} {day} {:02}:{:02}:{:02} {year}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |since| since.as_secs_f64())
}

pub fn ago(at: f64) -> String {
    let minutes = ((now() - at) / 60.0) as i64;
    if minutes < 120 {
        format!("{minutes} min")
    } else {
        format!("{} h", minutes / 60)
    }
}

/// On one line, at most `limit` characters (160 where Python says nothing).
pub fn short(text: &str, limit: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= limit {
        text
    } else {
        text.chars().take(limit - 1).chain(['…']).collect()
    }
}

/// The words as given, or from standard input for `-`.
pub fn words_from(caller: &Caller, value: &str) -> Result<String> {
    let given = if value == "-" {
        let mut bytes = Vec::new();
        (&caller.input).read_to_end(&mut bytes)?;
        decode(&bytes)
    } else {
        value.to_string()
    };
    match given.trim() {
        "" => stop("Say it in words, in quotes behind the command."),
        words => Ok(words.to_string()),
    }
}

/// This agent's own ID where the app gives one.
pub fn me(caller: &Caller, book: &Value) -> String {
    let thread = if book.is("shared") { "" } else { caller.var("T3CODE_THREAD_ID") };
    match caller.var("AGENT_ID") {
        "" => thread.to_string(),
        agent => format!("{thread}:{agent}"),
    }
}

/// The files in which the app of this agent keeps what it says and does, the last one written in front.
pub fn notes(caller: &Caller) -> Vec<PathBuf> {
    let agent = caller.var("AGENT_ID"); // A subagent has a file of its own, and only that one says what it did.
    let mut found = Vec::new();
    for (app, key) in sessions(caller) {
        if key.chars().count() < 8 || !key.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
            continue;
        }
        // Also a folder that was made for this one agent: its session is written there.
        let (usual, variable) = app.folder_names();
        let folder = match caller.var_os(variable).filter(|folder| !folder.is_empty()) {
            Some(folder) => caller.folder.join(folder),
            None => caller.home().join(usual),
        };
        for place in app.transcripts(key, agent) {
            found.extend(matching(&folder, &place));
        }
    }
    let mut dated = Vec::new();
    for file in found {
        let Ok(changed) = fs::metadata(&file).and_then(|meta| meta.modified()) else { return Vec::new() };
        dated.push((changed, file));
    }
    dated.sort_by(|one, other| other.0.cmp(&one.0));
    dated.into_iter().map(|(_, file)| file).collect()
}

/// The apps whose session this command says it is in: two where one's agent runs inside another's.
pub fn sessions(caller: &Caller) -> Vec<(Provider, &str)> {
    ALL.into_iter().map(|app| (app, caller.var(app.session_var()))).filter(|(_, key)| !key.is_empty()).collect()
}

pub fn model(caller: &Caller) -> String {
    let Some(said) = notes(caller).first().and_then(|file| fs::read(file).ok()) else { return String::new() };
    let mark = b"\"model\":\"";
    for at in memchr::memmem::rfind_iter(&said, mark) {
        let rest = &said[at + mark.len()..];
        if let Some(end) = memchr::memchr(b'"', rest) {
            if rest.first().is_some_and(u8::is_ascii_lowercase) {
                return decode(&rest[..end]);
            }
        }
    }
    String::new()
}

/// What the user typed to this agent since then, the last first. None when nobody can know.
pub fn typed(caller: &Caller, since: f64) -> Option<Vec<String>> {
    let [(app, _)] = sessions(caller)[..] else { return None };
    let (mut known, mut found) = (false, Vec::new());
    for file in notes(caller) {
        let data = fs::read(file).ok()?;
        for (at, words) in agent_walls::guard::typed(app, &data)? {
            known = true;
            if moment(at.as_bytes()).is_some_and(|at| at + 1.0 < since) {
                break;
            }
            found.extend(words);
        }
    }
    known.then_some(found)
}

/// The seconds of a time such as 2027-01-01T11:13:42.
fn moment(text: &[u8]) -> Option<f64> {
    static STAMP: std::sync::LazyLock<regex::bytes::Regex> = std::sync::LazyLock::new(|| regex::bytes::Regex::new("(?-u)(\\d{4})-(\\d\\d)-(\\d\\d)T(\\d\\d):(\\d\\d):(\\d\\d)").expect("a fixed pattern"));
    let when = STAMP.captures(text)?;
    let part = |at: usize| std::str::from_utf8(&when[at]).ok().and_then(|part| part.parse::<i64>().ok()).unwrap_or(0);
    Some((days(part(1), part(2), part(3)) * 86400 + part(4) * 3600 + part(5) * 60 + part(6)) as f64)
}

/// Whether one of this agent's tool calls since then names one of these. None when nobody can know: it keeps no session
/// file, or one whose calls are not in a known form. What a call printed does not count, only what it asked for.
pub fn opened(caller: &Caller, needles: &[String], since: f64) -> Option<bool> {
    let stamp = regex::bytes::Regex::new("(?-u)\"timestamp\": ?\"(\\d+)-(\\d+)-(\\d+)T(\\d+):(\\d+):(\\d+)").ok()?;
    let has = |line: &[u8], word: &str| memchr::memmem::find(line, word.as_bytes()).is_some();
    let mut known = false;
    for file in notes(caller) {
        let data = fs::read(file).ok()?;
        for line in data.split(|&byte| byte == b'\n') {
            let call = ["\"tool_use\"", "\"function_call\"", "\"custom_tool_call\"", "\"local_shell_call\""].iter().any(|mark| has(line, mark));
            if !call || has(line, "\"tool_result\"") {
                continue;
            }
            let Some(when) = stamp.captures(line) else { continue };
            let part = |at: usize| std::str::from_utf8(&when[at]).ok().and_then(|part| part.parse::<i64>().ok()).unwrap_or(0);
            let at = days(part(1), part(2), part(3)) * 86400 + part(4) * 3600 + part(5) * 60 + part(6);
            if (at + 1) as f64 >= since {
                known = true;
                if needles.iter().any(|needle| has(line, needle)) {
                    return Some(true);
                }
            }
        }
    }
    known.then_some(false)
}

/// Those of these pictures that this agent did not open since then. None when nobody can know.
pub fn unopened(caller: &Caller, pictures: &[String], since: f64) -> Option<Vec<String>> {
    let pattern = |picture: &String| {
        let name = path(picture).file_name().unwrap_or_default().as_bytes().iter().map(|b| format!("\\x{b:02x}")).collect::<String>();
        regex::bytes::Regex::new(&format!("(?-u)path\\W{{1,6}}[^\"\\\\]*{name}")).ok()
    };
    let mut wanted: Vec<_> = pictures.iter().map(|picture| (picture, pattern(picture))).collect();
    let files = if wanted.is_empty() { Vec::new() } else { notes(caller) };
    let stamp = regex::bytes::Regex::new("(?-u)\"timestamp\": ?\"(\\d+)-(\\d+)-(\\d+)T(\\d+):(\\d+):(\\d+)").ok()?;
    'files: for file in &files {
        let Ok(file) = File::open(file) else { break };
        let mut lines = std::io::BufReader::new(file);
        let mut line = Vec::new();
        loop {
            line.clear();
            match std::io::BufRead::read_until(&mut lines, b'\n', &mut line) {
                Ok(0) => break,
                Err(_) => break 'files,
                Ok(_) => {}
            }
            if memchr::memmem::find(&line, b"path").is_none() {
                continue;
            }
            let Some(when) = stamp.captures(&line) else { continue };
            let part = |at: usize| std::str::from_utf8(&when[at]).ok().and_then(|part| part.parse::<i64>().ok()).unwrap_or(0);
            let at = days(part(1), part(2), part(3)) * 86400 + part(4) * 3600 + part(5) * 60 + part(6);
            if (at + 1) as f64 >= since {
                wanted.retain(|(_, name)| !name.as_ref().is_some_and(|name| name.is_match(&line)));
            }
        }
    }
    (!files.is_empty()).then(|| wanted.into_iter().map(|(picture, _)| picture.clone()).collect())
}

/// Days since 1970 and back, in the calendar of today.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let day = z - era * 146097;
    let year = (day - day / 1460 + day / 36524 - day / 146096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let (day, month) = (of_year - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    (year + era * 400 + i64::from(month <= 2), month, day)
}

pub fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719468
}
