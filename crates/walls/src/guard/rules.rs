//! What an app refuses or asks about by itself. It only sees the room that the guard puts around a command, so the guard
//! asks the same of the agent's own command first. Codex: its `is_dangerous_command.rs`, its `.rules` files and how this
//! turn of it asks. Claude and Antigravity: the user's rules. Also the paths that a command names.
//!
//! A fault is an `Err`, which the guard answers with a refusal.

use crate::guard::{home, is_space, is_word};
use crate::json::{self, Value};
use agent_base::provider::Provider;
use memchr::{memchr, memmem, memrchr};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

mod script;

pub use script::{bare, commands, commands_and_outputs, Word};

/// What kind of fault it is, named in the refusal.
pub type Fault = &'static str;

/// Codex's `dangerous_command_match`. Judged for Codex alone, on purpose: it is Codex's own rule, which the room hides
/// from it (925cc35), and no rule of the harness's. Claude and Google have the user's rules instead.
fn forced_rm(argv: &[&str], depth: usize) -> Result<bool, Fault> {
    if depth > 8 {
        return Ok(true);
    }
    let name = argv.first().map_or("", |first| first.rsplit('/').next().unwrap_or(""));
    let mut rest = argv.get(1..).unwrap_or(&[]);
    let forces = |word: &&str| *word == "--force" || word.strip_prefix('-').is_some_and(|flags| !flags.starts_with('-') && flags.split('\n').next().unwrap_or("").contains('f'));
    let sets = |word: &str| !word.starts_with(['-', '=']) && word.contains('=');
    match name {
        "rm" => Ok(rest.iter().take_while(|word| **word != "--").any(forces)),
        "sudo" => forced_rm(rest, depth + 1),
        "env" => {
            while rest.first().is_some_and(|word| matches!(*word, "-i" | "--ignore-environment") || sets(word)) {
                rest = &rest[1..];
            }
            forced_rm(rest.strip_prefix(&["--"]).unwrap_or(rest), depth + 1)
        }
        "trap" => match rest.strip_prefix(&["--"]).unwrap_or(rest).first() {
            Some(script) if !script.starts_with('-') => forced_rm(&["sh", "-c", script], depth + 1),
            _ => Ok(false),
        },
        "bash" | "zsh" | "sh" if rest.len() == 2 && matches!(rest[0], "-c" | "-lc") => script_removes(rest[1], depth + 1),
        _ => Ok(false),
    }
}

/// A command whose name is not surely known is skipped, as are single words like that in its arguments.
fn script_removes(script: &str, depth: usize) -> Result<bool, Fault> {
    for each in commands(script, depth)?.0 {
        let each = bare(&each);
        if each.first().is_some_and(|first| first.1.is_some()) {
            let argv: Vec<&str> = each.iter().filter_map(|word| word.1.as_deref()).collect();
            if forced_rm(&argv, depth)? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// The `.rules` files of a folder, in the order of their names.
fn rule_files(folder: &Path) -> Vec<PathBuf> {
    let Ok(listed) = fs::read_dir(folder.join("rules")) else { return Vec::new() };
    let mut files: Vec<PathBuf> = listed
        .flatten()
        .filter(|each| {
            let name = each.file_name();
            name.as_bytes().ends_with(b".rules") && !name.as_bytes().starts_with(b".")
        })
        .map(|each| each.path())
        .collect();
    files.sort();
    files
}

/// What a program says within five seconds, when it ends well.
fn says(command: &mut Command) -> Result<Vec<u8>, Fault> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_| "FileNotFoundError")?;
    let until = Instant::now() + Duration::from_secs(5);
    let mut said = Vec::new();
    let mut ended = false;
    if let Some(mut from) = child.stdout.take() {
        let mut part = [0; 4096];
        while !ended {
            let left = until.saturating_duration_since(Instant::now()).as_millis() as i32;
            let mut wait = libc::pollfd { fd: from.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            if left == 0 || unsafe { libc::poll(&mut wait, 1, left) } <= 0 {
                break;
            }
            match from.read(&mut part) {
                Ok(0) | Err(_) => ended = true,
                Ok(size) => said.extend_from_slice(&part[..size]),
            }
        }
    }
    while ended && Instant::now() < until {
        match child.try_wait() {
            Ok(Some(status)) => return if status.success() { Ok(said) } else { Err("CalledProcessError") },
            Ok(None) => std::thread::sleep(Duration::from_millis(2)),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Err("TimeoutExpired")
}

/// Why Codex would refuse this command or ask the user about it, or nothing.
pub fn codex(script: &str, project: &Path) -> Result<Option<String>, Fault> {
    if script_removes(script, 1)? {
        return Ok(Some(
            "Not run: rm -f style commands are not permitted. Use a safer approach (Codex's own rule: without the harness it would refuse this or ask the user, and it cannot see it behind this project's walls)."
                .into(),
        ));
    }
    let own = Provider::Codex.own_folder(&home());
    let files: Vec<PathBuf> = [own, project.join(Provider::Codex.folder_names().0)].iter().flat_map(|folder| rule_files(folder)).collect();
    let (found, plain) = commands(script, 0)?;
    // Codex holds its rules only against the single commands of such a script.
    if files.is_empty() || !plain {
        return Ok(None);
    }
    for each in found {
        let mut asked = Command::new(Provider::Codex.app());
        asked.args(["execpolicy", "check"]);
        for file in &files {
            asked.arg("--rules").arg(file);
        }
        asked.arg("--").args(each.iter().filter_map(|word| word.1.as_ref()));
        let answer = json::parse(&says(&mut asked)?).ok_or("JSONDecodeError")?;
        let Value::Obj(_) = answer else { return Err("AttributeError") };
        if let Some(decision @ (b"prompt" | b"forbidden")) = answer.get("decision").and_then(Value::str) {
            let decision = String::from_utf8_lossy(decision);
            return Ok(Some(format!("Not run: your Codex rules say `{decision}` for this command, and Codex cannot see it behind this project's walls.")));
        }
    }
    Ok(None)
}

/// Codex tells the hook `default` for every way of asking. What this turn really runs with stands in the session's own
/// file. None: the file is there, but is no longer written as it was.
pub fn codex_never_asks(said: &Value) -> Option<bool> {
    // None at all, as with `--ephemeral`, or a file that cannot be read: nobody knows.
    let Some(file) = said.get("transcript_path").and_then(Value::str).and_then(|path| File::open(OsStr::from_bytes(path)).ok()) else { return Some(false) };
    let size = file.metadata().map_or(0, |found| found.len() as usize);
    if size == 0 {
        return Some(false);
    }
    // Mapped, as it grows to many megabytes and only its end is looked at.
    let start = unsafe { libc::mmap(std::ptr::null_mut(), size, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0) };
    if start == libc::MAP_FAILED {
        return Some(false);
    }
    let quiet = in_turns(unsafe { std::slice::from_raw_parts(start.cast::<u8>(), size) }, said.get("turn_id"));
    unsafe { libc::munmap(start, size) };
    quiet
}

fn in_turns(text: &[u8], turn_id: Option<&Value>) -> Option<bool> {
    let mark = br#""type":"turn_context""#;
    memmem::find(text, mark)?;
    let mut at = text.len();
    while let Some(found) = memmem::rfind(&text[..at], mark) {
        at = found;
        let from = memrchr(b'\n', &text[..at]).map_or(0, |end| end + 1);
        let to = memchr(b'\n', &text[at..]).map_or(text.len(), |end| at + end);
        let line = &text[from..to];
        // Half a line: nobody knows.
        let Some(said) = std::str::from_utf8(line).ok().and_then(|_| json::parse(line)) else { return Some(false) };
        let turn = said.get("payload")?;
        if !turn.get("turn_id")?.same(turn_id?) {
            continue;
        }
        let policy = turn.get("approval_policy")?;
        let off = |name: &str| matches!(policy.get("granular").and_then(|granular| granular.get(name)), Some(Value::Bool(false)));
        let quiet = policy.str() == Some(b"never") || off("sandbox_approval") && off("rules");
        if !quiet {
            return Some(false);
        }
        return Some(turn.get("sandbox_policy")?.get("type")?.str() == Some(b"danger-full-access"));
    }
    Some(false)
}

/// For `usage.guarded`: Codex, run so that it asks, can run nothing in a project.
pub fn note_codex_asks(asks: bool, unread: bool, cache: &Path) {
    let note = cache.join("codex-asks");
    if !asks {
        // It works inside the walls again, so if it asks another time, the user hears of it again.
        if fs::remove_file(note).is_ok() {
            if let Ok(caller) = crate::task::Caller::own() {
                let _ = crate::task::problems::forget(&caller, "codex-asks");
                let _ = crate::task::problems::forget(&caller, "codex-unread");
            }
        }
        return;
    }
    let _ = fs::create_dir_all(cache);
    // Written each time, as the age of the note counts.
    let _ = fs::write(note, if unread { "unread" } else { "" });
}

// ---------------------------------------------------------------- Claude and Antigravity

/// What Claude strips before it matches a rule.
pub(super) fn without_wrappers(words: &[Word]) -> &[Word] {
    let mut words = bare(words);
    while let Some((name, mut rest)) = words.split_first() {
        match name.0.as_str() {
            "timeout" | "time" | "nice" | "nohup" | "stdbuf" | "command" | "builtin" | "noglob" => {
                if name.0 == "command" && rest.first().is_some_and(|word| word.0 == "-v") {
                    break;
                }
                while let Some(option) = rest.first().filter(|word| word.0.starts_with('-')) {
                    let size = if matches!(option.0.as_str(), "-n" | "-s" | "-k") { 2 } else { 1 };
                    rest = &rest[size.min(rest.len())..];
                }
                words = &rest[usize::from(name.0 == "timeout").min(rest.len())..];
            }
            "xargs" if rest.first().is_some_and(|word| !word.0.starts_with('-')) => words = rest,
            _ => break,
        }
    }
    words
}

/// A pattern in which only `*` stands for anything.
fn glob(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(mut rest) = parts.next().and_then(|first| text.strip_prefix(first)) else { return false };
    let Some(mut part) = parts.next() else { return rest.is_empty() };
    for next in parts {
        let Some(at) = rest.find(part) else { return false };
        rest = &rest[at + part.len()..];
        part = next;
    }
    rest.ends_with(part)
}

fn claude_matches(rule: &str, text: &str) -> bool {
    if matches!(rule, "*" | "Bash" | "Bash(*)") {
        return true;
    }
    let Some(inner) = rule.strip_prefix("Bash(").and_then(|rest| rest.strip_suffix(')')) else { return false };
    let wanted = inner.strip_suffix(":*").map_or_else(|| inner.to_string(), |start| format!("{start} *"));
    match wanted.strip_suffix(" *").filter(|start| !start.contains('*')) {
        Some(start) => text.strip_prefix(start).is_some_and(|rest| rest.is_empty() || rest.starts_with(' ')),
        None => glob(&wanted, text),
    }
}

fn antigravity_matches(rule: &str, words: &[&str]) -> Result<bool, Fault> {
    let Some(wanted) = rule.strip_prefix("command(").and_then(|rest| rest.strip_suffix(')')) else { return Ok(false) };
    if wanted == "*" {
        return Ok(true);
    }
    let parts: Vec<&str> = wanted.strip_prefix("regex:").unwrap_or(wanted).split(is_space).filter(|part| !part.is_empty()).collect();
    if parts.len() > words.len() {
        return Ok(false);
    }
    if !wanted.starts_with("regex:") {
        return Ok(parts == words[..parts.len()]);
    }
    for (part, word) in parts.iter().zip(words) {
        if !regex::Regex::new(&format!(r"\A(?:{part})\z")).map_err(|_| "error")?.is_match(word) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The user's own rule that stops this command in Claude or Antigravity (`agy`): ("deny" or "ask", the rule), or nothing.
pub fn users(app: Provider, script: &str, project: &Path) -> Result<Option<(&'static str, String)>, Fault> {
    let own = app.own_folder(&home());
    let files = match app {
        // Its grants for one project stand in `~/.gemini/config/projects/`, under keys that nothing here shows.
        Provider::Google => vec![own.join("antigravity-cli/settings.json")],
        Provider::Claude => {
            let shared = project.join(app.folder_names().0);
            vec![own.join("settings.json"), shared.join("settings.json"), shared.join("settings.local.json"), "/etc/claude-code/managed-settings.json".into()]
        }
        // Its rules are files of another kind: `codex` asks it about them.
        Provider::Codex => Vec::new(),
    };
    let mut lists = [("deny", Vec::new()), ("ask", Vec::new())];
    for file in files {
        // The app passes over a file that cannot be read this way, too.
        let Some(settings) = fs::read(file).ok().and_then(|text| json::parse(&text)) else { continue };
        let Some(said) = settings.get("permissions") else { continue };
        let Value::Obj(_) = said else { return Err("AttributeError") };
        for (kind, list) in &mut lists {
            match said.get(kind) {
                None => {}
                Some(Value::Arr(rules)) => list.extend(rules.iter().cloned()),
                Some(Value::Str(text)) => list.extend(String::from_utf8_lossy(text).chars().map(|c| Value::text(c.to_string()))),
                Some(Value::Obj(rules)) => list.extend(rules.iter().map(|rule| Value::text(&rule.0))),
                Some(_) => return Err("TypeError"),
            }
        }
    }
    if lists.iter().all(|(_, list)| list.is_empty()) {
        return Ok(None);
    }
    let found = commands(script, 0)?.0;
    let joined = |words: &[Word]| words.iter().map(|word| word.0.as_str()).collect::<Vec<_>>().join(" ");
    // Deny comes first.
    for (kind, list) in &lists {
        for words in &found {
            let mut unwrapped = without_wrappers(words);
            if app == Provider::Google && unwrapped.first().is_some_and(|word| word.0 == "env") {
                unwrapped = bare(&unwrapped[1..]);
            }
            let said: Vec<Vec<&str>> = [words.as_slice(), unwrapped].iter().map(|each| each.iter().map(|word| word.1.as_deref().unwrap_or(&word.0)).collect()).collect();
            let written = [joined(words), joined(bare(words)), joined(unwrapped)];
            for rule in list {
                let rule = String::from_utf8_lossy(rule.str().ok_or("TypeError")?);
                let matches = if app == Provider::Google {
                    antigravity_matches(&rule, &said[0])? || antigravity_matches(&rule, &said[1])?
                } else {
                    written.iter().any(|text| claude_matches(&rule, text))
                };
                if matches {
                    return Ok(Some((kind, rule.into_owned())));
                }
            }
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------- the paths that a command names

/// Where a command names a path from the root or home, or a folder after `cd` or `-C`.
pub fn named(command: &[u8], folder: &Path) -> Vec<PathBuf> {
    // Each character with where it starts; a byte that is no UTF-8 is a character of a path like any other.
    let mut text = Vec::with_capacity(command.len());
    let mut at = 0;
    for chunk in command.utf8_chunks() {
        for c in chunk.valid().chars() {
            text.push((at, c));
            at += c.len_utf8();
        }
        for _ in chunk.invalid() {
            text.push((at, '\u{fffd}'));
            at += 1;
        }
    }
    let ends = |c: char, more: &str| is_space(c) || "'\"`;|&<>()".contains(c) || more.contains(c);
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let (from, first) = text[at];
        let rest = &command[from..];
        let before = &command[..from];
        let apart = at == 0 || !(is_word(text[at - 1].1) || "./~$}-".contains(text[at - 1].1));
        let start = ["/", "~/", "$HOME/", "${HOME/", "$HOME}/", "${HOME}/"].iter().find(|each| rest.starts_with(each.as_bytes())).filter(|_| apart);
        let after_cd = before.ends_with(b"cd ") && (at < 4 || !is_word(text[at - 4].1));
        let size = if let Some(start) = start {
            start.len() + text[at + start.len()..].iter().take_while(|(_, c)| !ends(*c, "=:,")).count()
        } else if (after_cd || before.ends_with(b" -C ")) && !ends(first, "$~/-") {
            1 + text[at + 1..].iter().take_while(|(_, c)| !ends(*c, "")).count()
        } else {
            at += 1;
            continue;
        };
        let to = text.get(at + size).map_or(command.len(), |each| each.0);
        let mut word = command[from..to].to_vec();
        for variable in [b"$HOME".as_slice(), b"${HOME", b"$HOME}", b"${HOME}"].iter().rev() {
            if let Some(tail) = word.strip_prefix(*variable) {
                word = [b"~", tail].concat();
                break;
            }
        }
        let path = match word.strip_prefix(b"~/") {
            Some(tail) => home().join(OsStr::from_bytes(tail.strip_prefix(b"/").unwrap_or(tail))),
            None => folder.join(OsStr::from_bytes(&word)),
        };
        found.push(path);
        at += size;
    }
    found
}
