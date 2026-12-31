//! A shell script as the commands in it, each as its words.

use super::Fault;
use crate::guard::{is_space, is_word};
use memchr::{memchr, memrchr};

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
    /// What output is sent to, with the number of its command.
    outputs: Vec<(usize, Word)>,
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
        } else if self.redirected.contains('>') && !(self.redirected.ends_with('&') && raw.bytes().all(|c| c.is_ascii_digit() || c == b'-')) {
            self.outputs.push((self.found.len(), (raw, said)));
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
    commands_and_outputs(script, depth).map(|(found, plain, _)| (found, plain))
}

/// What a script's commands are, whether it is plain, and what each command sends its output to.
#[allow(clippy::type_complexity)]
pub fn commands_and_outputs(script: &str, depth: usize) -> Result<(Vec<Vec<Word>>, bool, Vec<(usize, Word)>), Fault> {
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
    Ok((scan.found, plain, scan.outputs))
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
