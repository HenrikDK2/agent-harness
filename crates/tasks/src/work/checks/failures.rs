//! Reading the problems that a run printed.

use regex::{Captures, Regex};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;
use super::check::DIED;

/// A kind of problem, as counted.
macro_rules! bad {
    () => {
        r"(?:errors?|warnings?|problems?|fail\w*)"
    };
}
/// Python has `(?<!\bexpected )` before this: see `expected`.
macro_rules! label {
    () => {
        r"\b(?P<label>errors|warnings|problems|failures|failed|fail)(?::? +|=)"
    };
}
pattern!(
    PROBLEM,
    concat!(
        r"(?i)error|fail|panic|warning|exception|not ok|traceback|fatal|abort|killed|cannot|unable|denied|missing|",
        r"undefined|unresolved|not found|no module|no such|refused|✗|✘|✕|✖|×|●|",
        // A crash, and lines that only say where.
        r"segmentation|core dumped|\bsig(?:segv|abrt|bus|ill|fpe|kill)\b|exit success|^(?: *--> *)?[^\s:]+\.\w+:\d|^/\S+\.\w+$"
    )
);
pattern!(BAD, concat!("(?i)", bad!()));
// Python has `(?!expected )` after the space of the first: see `counts`.
pattern!(BAD_COUNT, concat!(r"(?i)\b(?P<one>\d+) (?:\w+ )?", bad!(), r"\b|", label!(), r"(?P<other>\d+)\b"));
// `2 failed, 1 error` becomes `1 failed` when some are fixed.
pattern!(TALLY, concat!(r"(?i)[,;|]? *(?:# (?:\w+ )?", bad!(), r"\b|", label!(), "#)"));
// What differs between two runs of the same code: times, folders, addresses, and every number that stands alone.
// A number in a name stays, as in case_1, E0308 or test_add[2-3]. Python has `(?<=/nix/store/)` for the first.
pattern!(
    VARIES,
    concat!(
        r"(?i)(?P<store>/nix/store/)[0-9a-z]{32}|\d{4}-\d\d-\d\d[T ]\d\d[:_]\d\d(?:[:_]\d\d)?\S*|(?:/tmp|/dev/shm|/var/folders)/[^\s:'\x22]+|0x[0-9a-f]+|",
        r"(?:< ?)?\b(?:\d+(?:\.\d+)? ?(?:h|m|min|minutes?|s|secs?|seconds?|ms|[µun]s)\b ?)+(?:\(\d+:\d\d:\d\d\) ?)?|\[gw\d+\]"
    )
);
pattern!(NUMBER, r"\w\[[^\]]*\]|\b\d+(?:\.\d+)?\b");
// The first test that passes adds this.
pattern!(
    GOOD,
    concat!(
        r"(?i)[,;|]? *# (?:pass(?:ed|ing)?|skipped|ignored|pending|todo|deselected|total|xfailed|xpassed|expected fail)\b|",
        r"[,;|]? *\b(?:(?:skipped|expected failures)=|(?:Skipped|Incomplete|Risky): )#| *\((?:(?:, )?# (?:slow|leaky|flaky))+\)|",
        r"^There w(?:as|ere) | \((?:run `cargo |# duplicate).*\)$"
    )
);
// Success, and the progress of a build. The name in such a line may well be `returns_error`.
pattern!(
    FINE,
    concat!(
        r"\.\.\. (?:ok(?: \(\d[^)]*\))?$|ignored\b)|^\[ +(?:RUN|OK) +\]|^\[ *\d+(?:%|/\d+) ?\] (?:Building|Linking|Built|Generating|Compiling) |^>>> |^\s*(?:✓|✔|√|▶|ok\b|PASS\b|Passed\b|Start +\d+: |=== (?:RUN|PAUSE|CONT|NAME)|--- PASS)|Passed +[\d.]+ sec| OK +[\d.]+ ?s\b|' passed \(|",
        r"^warning: build failed, waiting for other jobs|^\s*Cancell?ing due to test failure|^A worker process has failed to exit gracefully|",
        r"^\s*# Subtest: |^test\w* \([\w.]+\)$|", // Only names of tests, before they ran.
        r"Failures: 0, Errors: 0\b|^\S+\.py [.FEsxX]+ *(?:\[.*\])?$|^\s*(?:Compiling|Checking|Download(?:ing|ed)) \S+ v\d|",
        r"^\s*(?:Running (?:unittests|tests/)|Doc-tests)|^\s*(?:\S*/)?(?:cc|c\+\+|gcc|g\+\+|clang(?:\+\+)?) |^test result: ok\.|^\[INFO\] Running |^\S+\.py: \d+ warnings?$|^\?\s.*\[no test files\]$|^\s*[○↓] "
    )
);
// The other part of Python's `FINE`, `^(?!.*FAIL).*\bPASSED\b`.
pattern!(PASSED, r"\bPASSED\b");
// Only passes on that a command failed, and not why.
pattern!(
    pub(super) PASSED_ON,
    concat!(
        r"^make(?:\[\d+\])?: \*\*\* .*\] Error \d+|^error: Recipe `.*` failed|ELIFECYCLE|[Cc]ommand failed with exit code|",
        r"^npm (?:ERR!|error) (?:Lifecycle script|code \d|errno \d|path|workspace|location|command|Exit status|Test failed|A complete log)|",
        r#"^error: script ".*" exited with code"#
    )
);
// `PASS: 3  FAIL: 1` is no success. Python has `(?<!due to test )` before the first.
pattern!(FAILED, r"(?i)(?P<word>\bfail(?:ed|ures?)?:? +[1-9])|\b[1-9]\d* fail(?:ed|ures?)\b");
pattern!(ANSI, "\x1b\\[[0-9;]*m");
pattern!(SPACED, r"([(\[]) +");
pattern!(PLURAL, r"(# (?:\w+ )?\w+?)s\b");
pattern!(SOME_PASSED, r"\d passed");
pattern!(WARNINGS, r"\d+ warnings?");

/// The matches that `refused` lets through, as a look-around would: after one that it refuses, the search goes on
/// one character further.
fn matches<'t>(pattern: &Regex, text: &'t str, refused: impl Fn(&Captures) -> bool) -> Vec<Captures<'t>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(each) = (at <= text.len()).then(|| pattern.captures_at(text, at)).flatten() {
        let Some(whole) = each.get(0) else { break };
        if refused(&each) {
            at = whole.start() + text[whole.start()..].chars().next().map_or(1, char::len_utf8);
        } else {
            at = whole.end().max(whole.start() + 1);
            found.push(each);
        }
    }
    found
}

/// Whether `words` ends just before `at`, and as a word of its own.
fn follows(text: &str, at: usize, words: &str) -> bool {
    let Some(start) = at.checked_sub(words.len()) else { return false };
    text.get(start..at).is_some_and(|before| before.eq_ignore_ascii_case(words))
        && !text[..start].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// `expected errors: 1` counts nothing.
fn expected(text: &str, found: &Captures) -> bool {
    found.name("label").is_some_and(|label| follows(text, label.start(), "expected "))
}

/// Each kind of problem that a line counts, with its number. The last of a kind counts.
fn counts(line: &str) -> BTreeMap<String, i64> {
    let line = VARIES.replace_all(line, "${store}#"); // `Failed 2.11 sec` is no count.
    let refused = |found: &Captures| {
        expected(&line, found) || found.name("one").is_some_and(|one| line.as_bytes().get(one.end() + 1..one.end() + 10).is_some_and(|next| next.eq_ignore_ascii_case(b"expected ")))
    };
    matches(&BAD_COUNT, &line, refused)
        .iter()
        .filter_map(|each| {
            let kind = BAD.find(&each[0])?.as_str().to_lowercase().chars().take(4).collect();
            let number = each.name("one").or_else(|| each.name("other"))?.as_str().parse().unwrap_or(i64::MAX);
            Some((kind, number))
        })
        .collect()
}

/// `(.)\1+` for these characters.
fn squeeze(text: &str) -> String {
    let mut out: String = String::with_capacity(text.len());
    for c in text.chars() {
        if !("=.*-".contains(c) && out.ends_with(c)) {
            out.push(c);
        }
    }
    out
}

/// A line without what differs between two runs or two folders.
pub(super) fn same_words(text: &str, cwd: &str) -> String {
    let text = if cwd.is_empty() { text.into() } else { text.replace(cwd, "") };
    let text = VARIES.replace_all(&text, "${store}#");
    let text = NUMBER.replace_all(&text, |found: &Captures| if found[0].contains('[') { found[0].to_string() } else { "#".into() });
    let text = squeeze(&GOOD.replace_all(&text, "")); // `[ 66%]` and `[100%]`
    let text = SPACED.replace_all(&text, "$1").replace("(#)", ""); // Some print the time only of what was slow.
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `str.splitlines`.
pub(super) fn lines(text: &str) -> impl Iterator<Item = &str> {
    let ends = |c: char| matches!(c, '\n' | '\r' | '\x0b' | '\x0c' | '\x1c'..='\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}');
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let Some(at) = rest.find(ends) else { return Some(std::mem::take(&mut rest)) };
        let line = &rest[..at];
        let end = if rest[at..].starts_with("\r\n") { 2 } else { rest[at..].chars().next().map_or(1, char::len_utf8) };
        rest = &rest[at + end..];
        Some(line)
    })
}

pub(super) fn most(one: &Value, other: &Map<String, Value>) -> Map<String, Value> {
    let mut all = one.as_object().cloned().unwrap_or_default();
    for (kind, number) in other {
        let held = all.get(kind).and_then(Value::as_i64).unwrap_or(0);
        all.insert(kind.clone(), held.max(number.as_i64().unwrap_or(0)).into());
    }
    all
}

/// {line: [times seen, {kind: highest number}, the lines as printed]}
#[cfg(test)]
pub fn problems(text: &str, cwd: &Path) -> Value {
    findings(text, cwd, None).problems
}

#[derive(Default)]
pub struct Findings {
    pub problems: Value,
    pub style: BTreeMap<String, u64>,
}

pub fn is_style(style: &Regex, line: &str) -> bool {
    style_line(style, &ANSI.replace_all(line, ""))
}

fn style_line(style: &Regex, line: &str) -> bool {
    !line.trim().is_empty() && !DIED.is_match(line) && !PASSED_ON.is_match(line) && style.is_match(line.trim())
}

pub fn without_style(text: &str, style: Option<&Regex>) -> String {
    match style {
        Some(style) => lines(text).filter(|line| !is_style(style, line)).collect::<Vec<_>>().join("\n"),
        None => text.to_string(),
    }
}

pub fn findings(text: &str, cwd: &Path, style: Option<&Regex>) -> Findings {
    gather(text, cwd, style, true)
}

/// Style faults among the problems, for the worker who can still mend them.
pub fn with_style(text: &str, cwd: &Path, style: Option<&Regex>) -> Value {
    gather(text, cwd, style, false).problems
}

fn gather(text: &str, cwd: &Path, style: Option<&Regex>, apart: bool) -> Findings {
    let cwd = cwd.to_string_lossy();
    let mut styled = BTreeMap::new();
    let mut found = Map::new();
    for line in lines(&ANSI.replace_all(text, "")) {
        let in_style = style.is_some_and(|style| style_line(style, line));
        if in_style && apart {
            let line = line.trim().replace(&*cwd, "");
            *styled.entry(line.trim_start_matches('/').to_string()).or_default() += 1;
            continue;
        }
        let fine = || FINE.is_match(line) || PASSED.is_match(line) && !line.contains("FAIL");
        let failed = || !matches(&FAILED, line, |found| found.name("word").is_some_and(|word| follows(line, word.start(), "due to test "))).is_empty();
        if !(in_style || PROBLEM.is_match(line) && (failed() || !fine()) || style.is_some() && (DIED.is_match(line) || PASSED_ON.is_match(line))) {
            continue;
        }
        let same = same_words(line, &cwd);
        let tallies = matches(&TALLY, &same, |found| expected(&same, found));
        let mut words = String::new();
        let mut at = 0;
        for each in tallies.iter().filter_map(|each| each.get(0)) {
            words.push_str(&same[at..each.start()]);
            at = each.end();
        }
        words.push_str(&same[at..]);
        let words = PLURAL.replace_all(&words, "$1").into_owned(); // `1 file`, `2 files`
        let entry = found.entry(words).or_insert_with(|| json!([0, {}, []]));
        entry[0] = (entry[0].as_i64().unwrap_or(0) + 1).into();
        let printed = line.trim();
        if let Some(held) = entry[2].as_array_mut() {
            if held.len() < 20 && !held.iter().any(|each| each == printed) {
                held.push(printed.into());
            }
        }
        // Another test that passes may use the same old call.
        let line = if SOME_PASSED.is_match(line) { WARNINGS.replace_all(line, "") } else { line.into() };
        let numbers = counts(&line).into_iter().map(|(kind, number)| (kind, number.into())).collect();
        entry[1] = most(&entry[1], &numbers).into();
    }
    Findings { problems: Value::Object(found), style: styled }
}

/// Older runs kept both kinds in the same list.
pub fn separate(found: &mut Value, style: &Regex) -> BTreeMap<String, u64> {
    let mut styled = BTreeMap::new();
    if let Some(found) = found.as_object_mut() {
        found.retain(|_, entry| {
            let Some(printed) = entry[2].as_array() else { return true };
            let (mut style_lines, real): (Vec<_>, Vec<_>) = printed.iter().filter_map(Value::as_str).partition(|line| is_style(style, line));
            if style_lines.is_empty() {
                return true;
            }
            let keep = !real.is_empty();
            let times = if keep { style_lines.len() as u64 } else { entry[0].as_u64().unwrap_or(1) };
            let count = times.saturating_sub(style_lines.len() as u64 - 1).max(1);
            let first = style_lines.remove(0);
            styled.insert(first.to_string(), count);
            styled.extend(style_lines.into_iter().map(|line| (line.to_string(), 1)));
            if keep {
                let mut tallies = Value::Null;
                for line in &real {
                    let numbers = counts(line).into_iter().map(|(kind, number)| (kind, number.into())).collect();
                    tallies = most(&tallies, &numbers).into();
                }
                let real = json!(real);
                entry[0] = entry[0].as_u64().unwrap_or(0).saturating_sub(times).into();
                entry[1] = tallies;
                entry[2] = real;
            }
            keep
        });
    }
    styled
}

/// Whether a line names one of these files of the work at `cwd`: in full, or by the end of its path, as a tool prints it
/// from a folder further in. The end of another file's longer path is not enough: every package has its own `lib.rs`.
pub fn names_any(line: &str, files: &[String], cwd: &Path) -> bool {
    let line = line.replace(&*cwd.to_string_lossy(), "");
    let longer = |start, stop| in_longer(&line, start, stop, |name| cwd.join(name).is_file());
    names_in(&line, |word, start, stop| files.iter().any(|file| file.strip_suffix(word).is_some_and(|before| before.is_empty() || before.ends_with('/'))) && !longer(start, stop))
        || files.iter().any(|file| suffixes(file).take_while(|end| !end.chars().all(in_name)).any(|end| {
            line.match_indices(end).any(|(start, _)| odd_at(&line, start, start + end.len()) && !longer(start, start + end.len()))
        }))
}

fn names_in(line: &str, mut found: impl FnMut(&str, usize, usize) -> bool) -> bool {
    line.split(|c: char| !in_name(c)).any(|word| {
        let word = word.trim_start_matches("./").trim_start_matches('/').trim_end_matches('.');
        let start = word.as_ptr() as usize - line.as_ptr() as usize;
        !word.is_empty() && found(word, start, start + word.len())
    })
}

pub(super) fn style_files(style: &BTreeMap<&str, u64>, files: &[String]) -> Vec<String> {
    let mut names = BTreeMap::new();
    for file in files {
        for end in suffixes(file) {
            names.entry(end).and_modify(|held| *held = None).or_insert(Some(file.as_str()));
        }
    }
    let tracked: HashSet<&str> = files.iter().map(String::as_str).collect();
    let mut counts = BTreeMap::new();
    for (line, count) in style {
        let mut named = HashSet::new();
        names_in(line, |word, _, _| {
            if let Some(file) = tracked.get(word).copied().or_else(|| names.get(word).copied().flatten()) {
                named.insert(file);
            }
            false
        });
        for file in named {
            *counts.entry(file).or_insert(0_u64) += count;
        }
    }
    let mut files: Vec<_> = counts.into_iter().collect();
    files.sort_by_key(|(file, count)| (std::cmp::Reverse(*count), *file));
    files.into_iter().map(|(file, count)| format!("- {file} ({count})")).collect()
}

fn in_name(c: char) -> bool {
    c.is_alphanumeric() || "/._-+@".contains(c)
}

fn suffixes(file: &str) -> impl Iterator<Item = &str> {
    std::iter::once(file).chain(file.match_indices('/').map(|(at, _)| &file[at + 1..]))
}

/// A file with a space or another such sign in its name, which no split into words finds.
fn odd_at(line: &str, start: usize, stop: usize) -> bool {
    let before = &line[line[..start].rfind(|c| !in_name(c)).map_or(0, |at| at + line[at..].chars().next().map_or(1, char::len_utf8))..start];
    let after = line[stop..].trim_start_matches('.').chars().next().filter(|_| !line[stop..].starts_with(". "));
    matches!(before, "" | "/" | "./") && !after.is_some_and(in_name)
}

/// Look up printed names when there are many files to check against.
pub(super) struct FileNames {
    files: HashSet<String>,
    ends: HashSet<String>,
    odd: usize,
}

impl FileNames {
    pub fn new(files: Vec<String>) -> Self {
        let ends: HashSet<String> = files.iter().flat_map(|file| suffixes(file).map(String::from)).collect();
        let odd = ends.iter().filter(|end| !end.chars().all(in_name)).map(String::len).max().unwrap_or(0);
        Self { files: files.into_iter().collect(), ends, odd }
    }

    pub fn contains(&self, file: &str) -> bool {
        self.files.contains(file)
    }

    pub fn names(&self, line: &str, tracked: &Self) -> bool {
        let matches = |word: &str, start, stop| self.ends.contains(word) && !in_longer(line, start, stop, |name| tracked.files.contains(name));
        names_in(line, matches) || self.odd != 0 && line.char_indices().any(|(start, _)| {
            let rest = &line[start..];
            rest.char_indices().map(|(len, _)| len).skip(1).chain([rest.len()]).take_while(|len| *len <= self.odd)
                .any(|len| self.ends.contains(&rest[..len]) && !rest[..len].chars().all(in_name)
                    && odd_at(line, start, start + len) && matches(&rest[..len], start, start + len))
        })
    }
}

/// Whether this name is only a part of another file's, one with spaces: `spaces.txt` in `notes with spaces.txt`.
fn in_longer(line: &str, start: usize, stop: usize, exists: impl Fn(&str) -> bool) -> bool {
    const WORDS: usize = 8;
    let space = |c: char| c == ' ';
    let starts: Vec<usize> = std::iter::once(start).chain(line[..start].rmatch_indices(space).map(|(at, _)| at + 1).take(WORDS)).chain(line[..start].rfind(|c| matches!(c, '"' | '\'' | '`')).map(|at| at + 1)).collect();
    let stops: Vec<usize> = std::iter::once(stop).chain(line[stop..].match_indices(|c| matches!(c, ' ' | ':' | '"' | '\'' | '`' | ',' | ')')).map(|(at, _)| stop + at).take(WORDS)).chain([line.len()]).collect();
    starts.iter().any(|&from| {
        stops.iter().any(|&to| {
            let name = line[from..to].trim_start_matches("./").trim_start_matches('/');
            name.len() > stop - start && name.contains(space) && name.trim() == name && exists(name)
        })
    })
}

/// The problems of one run that another of the same work has too, as often as both do.
pub(super) fn shared(one: &Value, other: &Value) -> Value {
    let less = |a: &Value, b: &Value| a.as_i64().unwrap_or(0).min(b.as_i64().unwrap_or(0));
    let both = one.as_object().into_iter().flatten().filter_map(|(key, entry)| {
        let same = other.get(key)?;
        let kinds: Map<String, Value> = entry[1].as_object()?.iter().map(|(kind, count)| (kind.clone(), less(count, &same[1][kind.as_str()]).into())).collect();
        Some((key.clone(), json!([less(&entry[0], &same[0]), kinds, entry[2]])))
    });
    Value::Object(both.collect())
}

/// The problems in ours that theirs does not have, or has fewer of.
pub(super) fn differences<'a>(ours: &'a Value, theirs: &'a Value) -> impl Iterator<Item = (&'a Value, &'a Value)> {
    ours.as_object().into_iter().flatten().filter_map(|(key, entry)| {
        let old = &theirs[key.as_str()];
        let more = entry[0].as_i64() > Some(old[0].as_i64().unwrap_or(0))
            || entry[1].as_object().into_iter().flatten().any(|(kind, count)| count.as_i64() > Some(old[1][kind.as_str()].as_i64().unwrap_or(0)));
        more.then_some((entry, old))
    })
}

pub(super) fn added(ours: &Value, theirs: &Value) -> Vec<String> {
    let mut new = Vec::new();
    for (entry, old) in differences(ours, theirs) {
        let lines = strings(&entry[2]);
        let before = strings(&old[2]);
        let fresh: Vec<String> = lines.iter().filter(|line| !before.contains(line)).cloned().collect();
        new.extend(if fresh.is_empty() { lines.into_iter().take(1).collect() } else { fresh });
    }
    new
}

/// Each asked line gets one answer. A repeated answer can only answer a repeated question.
pub(super) struct Answers {
    pub failed: Vec<String>,
    pub passed: Vec<String>,
}

/// None when one got no answer, unless `some` are enough.
pub(super) fn answers(asked: &[String], said: &str, cwd: &Path, some: bool) -> Option<Answers> {
    let mut waiting = BTreeMap::new();
    for line in asked {
        *waiting.entry(same_words(line, "")).or_insert(0) += 1;
    }
    let cwd = cwd.to_string_lossy();
    let mut failed = Vec::new();
    let mut passed = Vec::new();
    for line in lines(&ANSI.replace_all(said, "")) {
        let line = line.trim();
        let (line, to) = match line.strip_prefix("ok: ") {
            Some(line) => (line, &mut passed),
            None => (line, &mut failed),
        };
        if let Some(left) = waiting.get_mut(&same_words(line, &cwd)).filter(|left| **left > 0) {
            *left -= 1;
            to.push(line.to_string());
        }
    }
    (some || waiting.values().all(|left| *left == 0)).then_some(Answers { failed, passed })
}

pub(super) fn strings(list: &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(|each| each.as_str().map(String::from)).collect()
}

/// Each once, the first of it.
pub(super) fn once(all: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    all.into_iter().filter(|each| seen.insert(each.clone())).collect()
}

/// The first line of each problem.
pub fn firsts(found: &Value) -> impl Iterator<Item = &str> {
    found.as_object().into_iter().flatten().filter_map(|(_, entry)| entry[2][0].as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From tests/test_task_trouble.py, which called the Python functions.
    #[test]
    fn numbers_and_crashes_in_real_output() {
        let mut same = vec![
            ("Tests: 1 failed, 1 passed, 2 total", "Tests: 1 failed, 2 passed, 3 total"),
            ("5 examples, 1 failure", "6 examples, 1 failure"),
            ("Tests run: 5, Failures: 1", "Tests run: 6, Failures: 1"),
            ("Found 1 error in 1 file (checked 5 source files)", "Found 1 error in 1 file (checked 6 source files)"),
            ("==== 1 failed in 0.1s ====", "=== 1 failed, 1 passed in 1m 2s ==="),
            ("1 failure in 0.004 (0.005) seconds", "1 failure in 0.1 (0.2) seconds"),
            ("a.py:3:1: F401 `os` imported but unused", "a.py:9:1: F401 `os` imported but unused"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect::<Vec<_>>();
        let fine = [
            "test tests::returns_error ... ok",
            "t.py::test_raises_error PASSED [ 50%]",
            "--- PASS: TestParseError (0.00s)",
            "  ✓ throws an error (2 ms)",
            "Tests run: 3, Failures: 0, Errors: 0, Skipped: 0 - in a.B",
            "tests/test_errors.py ..F.   [100%]",
            "   Compiling thiserror v2.0.3",
            "gcc -Werror -c a.c",
            "1/2 Test #1: error_codes ......   Passed    0.01 sec",
            "[gw0] [ 50%] PASSED t.py::test_error",
            "PASS src/errors.test.js",
            "ok   pkg/errors 0.1s",
        ];
        same.extend(fine.iter().map(|line| ("x FAILED".to_string(), format!("x FAILED\n{line}"))));
        let new = [
            ("Tests run: 5, Failures: 1", "Tests run: 6, Failures: 2"),
            ("FAILED t.py::test_add[1-2]", "FAILED t.py::test_add[2-2]"),
            ("1 failed", "2 failed"),
            ("error: test failed, to rerun pass --lib", "error: test failed, to rerun pass --lib\n  process didn't exit successfully: `x` (signal: 11, SIGSEGV)"),
            ("a.py:3:1: F401 `os` imported but unused", "b.py:3:1: F401 `os` imported but unused"),
            ("error[E0308]: x", "error[E0309]: x"),
            ("warning: unused\n  --> src/a.rs:9:5", "warning: unused\n  --> src/b.rs:9:5"),
            ("error: x", "error: x\nSegmentation fault (core dumped)"),
        ];
        let more = |a: &str, b: &str| !added(&problems(b, Path::new(".")), &problems(a, Path::new("."))).is_empty();
        for (a, b) in &same {
            assert!(!more(a, b), "{a:?} {b:?}");
        }
        for (a, b) in new {
            assert!(more(a, b), "{a:?} {b:?}");
        }
    }

}
