//! What an app refuses or asks about by itself. It only sees the room that the guard puts around a command, so the guard
//! asks the same of the agent's own command first. Codex: its `is_dangerous_command.rs`, its `.rules` files and how this
//! turn of it asks. Claude and Antigravity: the user's rules. Also the paths that a command names.
//!
//! A fault is an `Err`, which the guard answers with a refusal.

use crate::guard::{home, is_space, is_word};
use crate::json::{self, Value};
use memchr::{memchr, memmem, memrchr};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// What kind of fault it is, named in the refusal.
pub type Fault = &'static str;

/// Quotes within quotes within quotes: more than anyone writes, and less than the stack holds.
const DEEPEST: usize = 40;

const KEYWORDS: [&str; 9] = ["if", "then", "elif", "else", "do", "while", "until", "!", "{"];

/// A word as written, and what it surely says.
pub type Word = (String, Option<String>);

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Comment,
    Quoted,
    Joined,
    Open,
    Close,
    Tick,
    Redirect,
    Op,
    Space,
    Other,
}

/// The piece of a script that starts here, and where it ends.
fn piece(script: &str, at: usize, last_brace: usize) -> (Kind, usize) {
    let rest = &script.as_bytes()[at..];
    let first = rest[0];
    // Only what ends a word for the shell: after any other blank `#` is part of one, and what follows runs.
    if first == b'#' && (at == 0 || b" \t\n;&|()".contains(&script.as_bytes()[at - 1])) {
        return (Kind::Comment, at + memchr(b'\n', rest).unwrap_or(rest.len()));
    }
    if first == b'\'' {
        if let Some(close) = memchr(b'\'', &rest[1..]) {
            return (Kind::Quoted, at + close + 2);
        }
    }
    if first == b'"' {
        let mut end = 1;
        while end < rest.len() {
            match rest[end] {
                b'\\' => end += 2,
                b'"' => return (Kind::Quoted, at + end + 1),
                _ => end += 1,
            }
        }
    }
    let among = |all: &[&str]| all.iter().find(|each| rest.starts_with(each.as_bytes())).map(|each| each.len());
    if rest.starts_with(b"\\\n") {
        return (Kind::Joined, at + 2);
    }
    if let Some(size) = among(&["$(", "<(", ">(", "("]) {
        return (Kind::Open, at + size);
    }
    if first == b')' {
        return (Kind::Close, at + 1);
    }
    if first == b'`' {
        return (Kind::Tick, at + 1);
    }
    let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
    let redirects = ["&>>", "&>", "<<<", "<<-", "<<", ">>", ">&", "<&", "<>", ">|", "<", ">"];
    if let Some(found) = redirects.iter().find(|each| rest[digits..].starts_with(each.as_bytes())) {
        return (Kind::Redirect, at + digits + found.len());
    }
    if let Some(size) = among(&["&&", "||", ";;&", ";;", ";&", "|&", ";", "&", "|", "\n"]) {
        return (Kind::Op, at + size);
    }
    let blanks = rest.iter().take_while(|&&c| c == b' ' || c == b'\t').count();
    if blanks > 0 {
        return (Kind::Space, at + blanks);
    }
    let one = script[at..].chars().next().map_or(1, char::len_utf8);
    if first == b'\\' {
        return (Kind::Other, at + 1 + script[at + 1..].chars().next().map_or(0, char::len_utf8));
    }
    if rest.starts_with(b"${") && last_brace >= at + 2 {
        if let Some(close) = memchr(b'}', &rest[2..]) {
            return (Kind::Other, at + close + 3);
        }
    }
    let plain = script[at..].find(|c| is_space(c) || "'\"\\`$;&|()<>".contains(c)).unwrap_or(rest.len());
    (Kind::Other, at + if plain > 0 { plain } else { one })
}

/// The commands within quotes or a here-document: what stands in `$( )`, one pair of brackets deep, or in backticks.
fn inside(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let closes = |from: usize| {
        let mut open = false;
        for (at, &c) in bytes.iter().enumerate().skip(from) {
            match c {
                b'(' if open => return None,
                b'(' => open = true,
                b')' if !open => return Some(at),
                b')' => open = false,
                _ => {}
            }
        }
        None
    };
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at..].starts_with(b"$(") {
            let end = closes(at + 2);
            // The bracket of a `case` pattern does not close this one: then all that follows is read.
            if text[at + 2..end.unwrap_or(text.len())].split(|c| !is_word(c)).any(|word| word == "case") {
                found.push(&text[at + 2..]);
                break;
            }
            if let Some(end) = end {
                found.push(&text[at + 2..end]);
                at = end + 1;
                continue;
            }
        } else if bytes[at] == b'`' {
            if let Some(size) = memchr(b'`', &bytes[at + 1..]) {
                found.push(&text[at + 1..at + 1 + size]);
                at += size + 2;
                continue;
            }
        }
        at += 1;
    }
    found
}

/// The line that ends a here-document, from `from` on: where it starts and ends.
fn closing(script: &str, from: usize, end: &str) -> Option<(usize, usize)> {
    let mut line = from;
    if line > 0 && script.as_bytes()[line - 1] != b'\n' {
        line += script[line..].find('\n')? + 1;
    }
    loop {
        let rest = &script[line..];
        let tabs = rest.bytes().take_while(|&c| c == b'\t').count();
        for skipped in 0..=tabs {
            let after = skipped + end.len();
            if rest[skipped..].starts_with(end) && (after == rest.len() || rest.as_bytes()[after] == b'\n') {
                return Some((line, line + after));
            }
        }
        line += rest.find('\n')? + 1;
    }
}

#[derive(Default)]
struct Scan {
    found: Vec<Vec<Word>>,
    words: Vec<Word>,
    word: Vec<Word>,
    redirected: String,
    ends: Vec<(String, bool)>,
    /// The `case` statements that are open within this bracket: whether a pattern of each comes next.
    cases: Vec<bool>,
}

impl Scan {
    fn end_word(&mut self) {
        if self.word.is_empty() {
            return;
        }
        let raw: String = self.word.iter().map(|each| each.0.as_str()).collect();
        let said: Option<String> = self.word.iter().map(|each| each.1.as_deref()).collect();
        self.word.clear();
        if self.redirected.is_empty() {
            self.words.push((raw, said));
            self.follow_case();
            return;
        }
        if matches!(self.redirected.trim_start_matches(|c: char| c.is_ascii_digit()), "<<" | "<<-") {
            let expands = said.as_ref() == Some(&raw);
            self.ends.push((said.unwrap_or_else(|| raw.trim_matches(['\\', '\'', '"']).to_string()), expands));
        }
        self.redirected.clear();
    }

    fn follow_case(&mut self) {
        let is_case = |words: &[Word]| words.len() == 2 && words[0].0 == "case";
        match bare(&self.words) {
            [case @ .., last] if last.0 == "in" && is_case(case) => self.cases.push(true),
            // `in` on a line of its own.
            [only] if only.0 == "in" && self.found.last().is_some_and(|before| is_case(bare(before))) => self.cases.push(true),
            [only] if only.0 == "esac" => drop(self.cases.pop()),
            _ => {}
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        if !self.words.is_empty() {
            self.found.push(std::mem::take(&mut self.words));
        }
    }
}

/// Every command in a shell script, also the nested ones, and whether the script is nothing but plain words joined by
/// `&&`, `||`, `;`, `|`.
pub fn commands(script: &str, depth: usize) -> Result<(Vec<Vec<Word>>, bool), Fault> {
    if depth > DEEPEST {
        return Err("RecursionError");
    }
    let mut scan = Scan::default();
    // What stood before each bracket that is still open, and whether it is a backtick.
    let mut outer: Vec<(Vec<Word>, Vec<Word>, Vec<bool>, bool)> = Vec::new();
    let mut plain = true;
    let last_brace = memrchr(b'}', script.as_bytes()).unwrap_or(0);
    let mut at = 0;
    while at < script.len() {
        let (kind, end) = piece(script, at, last_brace);
        let text = &script[at..end];
        at = end;
        // The brackets of a `case` pattern open nothing: the second ends it, and what follows is a command of its own.
        if matches!(text, "(" | ")") {
            scan.end_word();
            if scan.cases.last() == Some(&true) {
                if text == ")" {
                    scan.end_command();
                    if let Some(pattern) = scan.cases.last_mut() {
                        *pattern = false;
                    }
                    plain = false;
                    continue;
                }
                if scan.words.last().is_none_or(|word| word.0 == "in") {
                    plain = false;
                    continue;
                }
            }
        }
        match kind {
            Kind::Quoted => {
                let within = &text[1..text.len() - 1];
                let expands = || within.contains(['$', '`']) || within.as_bytes().windows(2).any(|two| two[0] == b'\\' && b"$`\"\\\n".contains(&two[1]));
                let literal = text.starts_with('\'') || !expands();
                if !literal && text.starts_with('"') {
                    for sub in inside(within) {
                        scan.found.extend(commands(sub, depth + 1)?.0);
                    }
                }
                scan.word.push((text.to_string(), literal.then(|| within.to_string())));
            }
            Kind::Other => {
                let unsure = (text.contains(['$', '\\', '*', '?', '[', ']', '{', '}', '~', '^', '#']) || text.starts_with('=')) && text != "{" && text != "!";
                scan.word.push((text.to_string(), (!unsure).then(|| text.to_string())));
            }
            Kind::Space | Kind::Joined => scan.end_word(),
            Kind::Comment => plain = false,
            Kind::Redirect => {
                if !scan.word.is_empty() && scan.word.iter().all(|each| each.0.bytes().all(|c| c.is_ascii_digit())) {
                    scan.word.clear();
                }
                scan.end_word();
                scan.redirected = text.to_string();
                plain = false;
            }
            _ if kind == Kind::Open || kind == Kind::Tick && !outer.last().is_some_and(|each| each.3) => {
                scan.word.push((text.to_string(), None));
                outer.push((std::mem::take(&mut scan.words), std::mem::take(&mut scan.word), std::mem::take(&mut scan.cases), kind == Kind::Tick));
                plain = false;
            }
            _ if matches!(kind, Kind::Close | Kind::Tick) && !outer.is_empty() => {
                scan.end_command();
                if let Some((words, word, cases, _)) = outer.pop() {
                    scan.words = words;
                    scan.word = word;
                    scan.cases = cases;
                }
            }
            // What joins or ends commands.
            _ => {
                scan.end_command();
                if matches!(text, ";;" | ";&" | ";;&") {
                    if let Some(pattern) = scan.cases.last_mut() {
                        *pattern = true;
                    }
                }
                plain = plain && matches!(text, "&&" | "||" | ";" | "|" | "\n");
                if text == "\n" && !scan.ends.is_empty() {
                    for (end, expands) in std::mem::take(&mut scan.ends) {
                        let close = closing(script, at, &end);
                        let body = &script[at..close.map_or(script.len(), |close| close.0)];
                        for sub in inside(if expands { body } else { "" }) {
                            scan.found.extend(commands(sub, depth + 1)?.0);
                        }
                        at = close.map_or(script.len(), |close| close.1);
                    }
                }
            }
        }
    }
    scan.end_command();
    let simple = |each: &Vec<Word>| !KEYWORDS.contains(&each[0].1.as_deref().unwrap_or("")) && !assigns(&each[0].0) && each.iter().all(|word| word.1.is_some());
    let plain = plain && scan.found.iter().all(simple);
    Ok((scan.found, plain))
}

/// `name=`, `name+=` or `name[..]=` at the start.
fn assigns(word: &str) -> bool {
    let mut rest = word.trim_start_matches(is_word);
    if rest.len() == word.len() {
        return false;
    }
    if let Some(index) = rest.strip_prefix('[') {
        if let Some((_, after)) = index.split_once(']') {
            rest = after;
        }
    }
    rest.strip_prefix('+').unwrap_or(rest).starts_with('=')
}

/// The command without the keywords and assignments before it.
pub fn bare(words: &[Word]) -> &[Word] {
    let at = words.iter().take_while(|word| KEYWORDS.contains(&word.0.as_str()) || assigns(&word.0)).count();
    &words[at..]
}

// ---------------------------------------------------------------- Codex

/// Codex's `dangerous_command_match`.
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
    let own = std::env::var_os("CODEX_HOME").filter(|value| !value.is_empty()).map_or_else(|| home().join(".codex"), PathBuf::from);
    let files: Vec<PathBuf> = [own, project.join(".codex")].iter().flat_map(|folder| rule_files(folder)).collect();
    let (found, plain) = commands(script, 0)?;
    // Codex holds its rules only against the single commands of such a script.
    if files.is_empty() || !plain {
        return Ok(None);
    }
    for each in found {
        let mut asked = Command::new("codex");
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
/// file. No file, as with `--ephemeral`, or another form: nobody knows.
pub fn codex_never_asks(said: &Value) -> bool {
    turn_never_asks(said).unwrap_or(false)
}

fn turn_never_asks(said: &Value) -> Option<bool> {
    let file = File::open(OsStr::from_bytes(said.get("transcript_path")?.str()?)).ok()?;
    let size = file.metadata().ok()?.len() as usize;
    if size == 0 {
        return None;
    }
    // Mapped, as it grows to many megabytes and only its end is looked at.
    let start = unsafe { libc::mmap(std::ptr::null_mut(), size, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0) };
    if start == libc::MAP_FAILED {
        return None;
    }
    let quiet = in_turns(unsafe { std::slice::from_raw_parts(start.cast::<u8>(), size) }, said.get("turn_id")?);
    unsafe { libc::munmap(start, size) };
    quiet
}

fn in_turns(text: &[u8], turn_id: &Value) -> Option<bool> {
    let mut at = text.len();
    while let Some(found) = memmem::rfind(&text[..at], br#""type":"turn_context""#) {
        at = found;
        let from = memrchr(b'\n', &text[..at]).map_or(0, |end| end + 1);
        let to = memchr(b'\n', &text[at..]).map_or(text.len(), |end| at + end);
        let line = &text[from..to];
        std::str::from_utf8(line).ok()?;
        let said = json::parse(line)?;
        let turn = said.get("payload")?;
        if !turn.get("turn_id")?.same(turn_id) {
            continue;
        }
        let policy = turn.get("approval_policy")?;
        let off = |name: &str| matches!(policy.get("granular").and_then(|granular| granular.get(name)), Some(Value::Bool(false)));
        let quiet = policy.str() == Some(b"never") || off("sandbox_approval") && off("rules");
        return Some(quiet && turn.get("sandbox_policy")?.get("type")?.str() == Some(b"danger-full-access"));
    }
    None
}

/// For `usage.guarded`: Codex, run so that it asks, can run nothing in a project.
pub fn note_codex_asks(asks: bool, cache: &Path) {
    let note = cache.join("codex-asks");
    if !asks {
        // It works inside the walls again, so if it asks another time, the user hears of it again.
        if fs::remove_file(note).is_ok() {
            if let Ok(caller) = crate::task::Caller::own() {
                let _ = crate::task::problems::forget(&caller, "codex-asks");
            }
        }
        return;
    }
    let _ = fs::create_dir_all(cache);
    if let Ok(file) = File::options().append(true).create(true).open(note) {
        let _ = file.set_modified(std::time::SystemTime::now());
    }
}

// ---------------------------------------------------------------- Claude and Antigravity

/// What Claude strips before it matches a rule.
fn without_wrappers(words: &[Word]) -> &[Word] {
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
pub fn users(app: &str, script: &str, project: &Path) -> Result<Option<(&'static str, String)>, Fault> {
    let files = if app == "agy" {
        vec![home().join(".gemini/antigravity-cli/settings.json")]
    } else {
        let own = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|value| !value.is_empty()).map_or_else(|| home().join(".claude"), PathBuf::from);
        vec![own.join("settings.json"), project.join(".claude/settings.json"), project.join(".claude/settings.local.json"), "/etc/claude-code/managed-settings.json".into()]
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
            if app == "agy" && unwrapped.first().is_some_and(|word| word.0 == "env") {
                unwrapped = bare(&unwrapped[1..]);
            }
            let said: Vec<Vec<&str>> = [words.as_slice(), unwrapped].iter().map(|each| each.iter().map(|word| word.1.as_deref().unwrap_or(&word.0)).collect()).collect();
            let written = [joined(words), joined(bare(words)), joined(unwrapped)];
            for rule in list {
                let rule = String::from_utf8_lossy(rule.str().ok_or("TypeError")?);
                let matches = if app == "agy" {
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
