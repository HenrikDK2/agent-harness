//! The project's check and the proofs.

use crate::waste;
use regex::{Captures, Regex};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsString;
use std::fmt::Display;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::{Instant, UNIX_EPOCH};

use super::repo::{self, Config, Fields, Repo, CONFIG};
use super::{builder, cleaning, copies, signal_fd, stop, stopped, Caller, Error, Later, Result};

pub const TIMED_OUT: i32 = 124;
/// Seconds. A run that takes this long is not for trying things out.
pub fn long() -> f64 {
    // Only the build that the tests run has this: they cannot wait that long. It only shortens.
    #[cfg(feature = "for-tests")]
    if let Some(short) = std::env::var("AGENT_TEST_LONG").ok().and_then(|said| said.parse::<f64>().ok()) {
        return short.min(120.0);
    }
    120.0
}
/// A picture's name in a text, whatever the case of the letters. Python's `IMAGE`.
pub const IMAGE: &str = r#"(?i)[^\s'"()<>=\[\]]+\.(?:png|jpe?g|webp|gif|svg)\b"#;
/// What a shell answers when the command itself is missing.
const CANNOT_RUN: [i32; 2] = [126, 127];

// ---------------------------------------------------------------- processes

pub fn pidfd(pid: i32) -> Option<OwnedFd> {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd as RawFd) })
}

/// Sleeps until one of these is readable, at most `ms` (-1: as long as it takes). Which are, or none after a signal.
pub fn poll(fds: &[RawFd], ms: i32) -> Vec<bool> {
    let mut waits: Vec<libc::pollfd> = fds.iter().map(|&fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
    let count = unsafe { libc::poll(waits.as_mut_ptr(), waits.len() as _, ms) };
    waits.iter().map(|wait| count > 0 && wait.revents != 0).collect()
}

/// (pid, parent, group, name) of every process.
fn processes() -> Vec<(i32, i32, i32, String)> {
    let Ok(all) = fs::read_dir("/proc") else { return Vec::new() };
    all.filter_map(|entry| {
        let pid: i32 = entry.ok()?.file_name().to_str()?.parse().ok()?;
        let stat = fs::read(format!("/proc/{pid}/stat")).ok()?;
        let stat = String::from_utf8_lossy(&stat);
        let (head, rest) = stat.rsplit_once(')')?;
        let mut fields = rest.split_ascii_whitespace().skip(1);
        Some((pid, fields.next()?.parse().ok()?, fields.next()?.parse().ok()?, head.split_once('(')?.1.to_string()))
    })
    .collect()
}

/// Whether it stands in line for a lock, such as one build at a time. That is not the check being slow.
fn waits_for_lock(group: i32) -> bool {
    let all = processes();
    // With a child, it has the lock and runs the command.
    let parents: HashSet<i32> = all.iter().map(|each| each.1).collect();
    all.iter().any(|(pid, _, of, name)| *of == group && name == "flock" && !parents.contains(pid))
}

fn kill_group(group: i32) {
    unsafe { libc::killpg(group, libc::SIGKILL) };
}

/// Ends what left the group of a command, such as a server that made a session of its own: it came back to this process,
/// which is its "subreaper". `before` are the children that were here already.
fn kill_adopted(before: &HashSet<i32>) {
    let own = std::process::id() as i32;
    let mut held = HashSet::new();
    loop {
        let all = processes();
        let mut found: Vec<i32> = all.iter().filter(|each| each.1 == own && !before.contains(&each.0)).map(|each| each.0).collect();
        let mut at = 0;
        while at < found.len() {
            let parent = found[at];
            found.extend(all.iter().filter(|each| each.1 == parent).map(|each| each.0));
            at += 1;
        }
        let fresh: Vec<i32> = found.iter().copied().filter(|pid| !held.contains(pid)).collect();
        if fresh.is_empty() {
            break;
        }
        for &pid in &fresh {
            // Stopped first, so that none starts another meanwhile.
            unsafe { libc::kill(pid, libc::SIGSTOP) };
        }
        held.extend(fresh);
    }
    for &pid in &held {
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    for pid in held {
        unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) };
    }
}

/// `{minutes:g}`
fn general(number: f64) -> String {
    let digits = if number == 0.0 { 0 } else { (5 - number.abs().log10().floor() as i32).max(0) as usize };
    let text = format!("{number:.digits$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').into()
    } else {
        text
    }
}

/// Exit code, output and seconds. It runs as `program room only GITDIR COMMAND`.
/// A command that hangs is stopped with everything it started.
/// `watch` looks at what runs below the command each second, and what it returns stops it too.
pub fn run(caller: &Caller, command: &str, cwd: &Path, minutes: f64, log: &Path, key: impl Display, mut watch: Option<&mut dyn FnMut(i32) -> Option<String>>) -> Result<(i32, String, f64)> {
    let logs = log.parent().unwrap_or(Path::new("."));
    let gitdir = logs.parent().and_then(Path::parent).unwrap_or(Path::new("."));
    fs::create_dir_all(logs)?;
    let began = Instant::now(); // This clock stands still while the computer sleeps.
    let own = std::process::id() as i32;
    let note = logs.join(format!("running-{key}-{own}"));
    for entry in fs::read_dir(logs)?.flatten() {
        if entry.file_name().as_bytes().starts_with(b"running-") {
            stop_orphan(&entry.path());
        }
    }
    let mut out = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(log)?;
    // Where this process is under other limits than the one who asked (the daemon's), the command goes under theirs.
    let mut words: Vec<OsString> = Vec::new();
    if builder::cgroup(own) != builder::cgroup(caller.pid) {
        words.extend(builder::of_its_own(caller, false).into_iter().map(OsString::from));
    }
    words.extend([builder::program(caller).into_os_string(), "room".into(), "only".into(), gitdir.into(), command.into()]);
    unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1) };
    let before: HashSet<i32> = processes().into_iter().filter(|each| each.1 == own).map(|each| each.0).collect();
    let mut start = caller.command(&words[0]);
    start.args(&words[1..]).current_dir(cwd).stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out.try_clone()?);
    unsafe {
        start.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = start.spawn()?;
    let pid = child.id() as i32;
    let mut waited = 0.0;
    // Nothing: it ended. Otherwise the code and the last line of what was stopped.
    let mut wait = || -> Result<Option<(i32, String)>> {
        fs::write(&note, format!("{pid} {}\n{own} {}", repo::started(pid), repo::started(own)))?;
        let ended = pidfd(pid).ok_or_else(io::Error::last_os_error)?;
        let mut looked = began;
        loop {
            let step = (minutes * 60.0 + waited - began.elapsed().as_secs_f64()).clamp(0.0, if watch.is_some() { 1.0 } else { 60.0 });
            let ready = poll(&[ended.as_raw_fd(), signal_fd()], (step * 1000.0).ceil() as i32);
            stopped()?;
            if ready[0] {
                return Ok(None);
            }
            if let Some(why) = watch.as_mut().and_then(|watch| watch(pid)) {
                return Ok(Some((1, format!("stopped: {why}"))));
            }
            if looked.elapsed().as_secs_f64() + 0.001 < 60.0 && began.elapsed().as_secs_f64() + 0.001 < minutes * 60.0 + waited {
                continue;
            }
            let gap = looked.elapsed().as_secs_f64();
            looked = Instant::now();
            // A sign of life, so a long check does not look like a silent worker.
            touch(&note, true);
            if waited < 5.0 * minutes * 60.0 && waits_for_lock(pid) {
                waited += gap;
            } else if began.elapsed().as_secs_f64() - waited >= minutes * 60.0 {
                return Ok(Some((TIMED_OUT, format!("stopped after {} minutes", general(minutes)))));
            }
        }
    };
    let watched = wait();
    let late = !matches!(watched, Ok(None));
    if late {
        kill_group(pid);
    }
    let status = child.wait();
    kill_group(pid); // What it left running would answer the next run, such as an old server.
    if late {
        kill_adopted(&before); // Also what made a group of its own.
    }
    let _ = fs::remove_file(&note);
    let status = status?.into_raw();
    let code = match watched? {
        Some((code, line)) => {
            out.seek(SeekFrom::End(0))?;
            out.write_all(format!("\nerror: {line}\n").as_bytes())?;
            code
        }
        None if libc::WIFSIGNALED(status) => -libc::WTERMSIG(status),
        None => libc::WEXITSTATUS(status),
    };
    out.seek(SeekFrom::Start(0))?;
    let mut said = Vec::new();
    out.read_to_end(&mut said)?;
    Ok((code, String::from_utf8_lossy(&said).into_owned(), began.elapsed().as_secs_f64() - waited))
}

/// Sets the times of a file to now.
fn touch(file: &Path, follow: bool) {
    let name = crate::sys::path(file);
    unsafe { libc::utimensat(libc::AT_FDCWD, name.as_ptr(), std::ptr::null(), if follow { 0 } else { libc::AT_SYMLINK_NOFOLLOW }) };
}

/// "PID WHEN" of a note, split.
fn process(line: &str) -> Option<(i32, &str)> {
    let (pid, when) = line.split_once(' ')?;
    Some((pid.parse().ok()?, when))
}

/// Stop what an `agent task` that was itself killed left running. Only if it is surely the same process.
pub fn stop_orphan(note: &Path) {
    let Ok(text) = fs::read_to_string(note) else { return };
    let [command, owner] = text.lines().collect::<Vec<_>>()[..] else { return };
    let (Some((pid, when)), Some((owner, since))) = (process(command), process(owner)) else { return };
    if repo::started(owner) == since {
        return;
    }
    if !when.is_empty() && repo::started(pid) == when {
        kill_group(pid);
    }
    let _ = fs::remove_file(note);
}

/// Stop the check or proof of a dropped task. `agent task` itself cleans up behind it.
pub fn stop_running(repo: &Repo, key: i64) {
    let Ok(logs) = fs::read_dir(repo.home.join("logs")) else { return };
    let start = format!("running-{key}-");
    for entry in logs.flatten().filter(|entry| entry.file_name().as_bytes().starts_with(start.as_bytes())) {
        let Ok(text) = fs::read_to_string(entry.path()) else { continue };
        let Some((owner, since)) = text.lines().nth(1).and_then(process) else { continue };
        // Held before the look, so that the number cannot go to another process in between.
        let held = pidfd(owner);
        if let Some(held) = held.filter(|_| repo::started(owner) == since) {
            unsafe { libc::kill(owner, libc::SIGTERM) };
            poll(&[held.as_raw_fd()], 10_000);
        }
    }
}

// ---------------------------------------------------------------- comparing with main

macro_rules! pattern {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).expect("a pattern of our own"));
    };
}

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

pattern!(MISSING, r"(?i)No module named|MODULE_NOT_FOUND|command not found|\bsh: .*: not found|executable file not found|is not recognized");
pattern!(RAN, r"\b(\d+ (passed|failed|tests?)|FAIL|FAILED|PASS)\b");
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
    PASSED_ON,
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
pattern!(PICTURE, IMAGE);
pattern!(SPLIT, r"[\s;&|]+");
pattern!(SCRIPTED, r"\b(make|just|npm|pnpm|yarn|bun)\b");
pattern!(WARNING, "(?i)warning");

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
fn same_words(text: &str, cwd: &str) -> String {
    let text = if cwd.is_empty() { text.into() } else { text.replace(cwd, "") };
    let text = VARIES.replace_all(&text, "${store}#");
    let text = NUMBER.replace_all(&text, |found: &Captures| if found[0].contains('[') { found[0].to_string() } else { "#".into() });
    let text = squeeze(&GOOD.replace_all(&text, "")); // `[ 66%]` and `[100%]`
    let text = SPACED.replace_all(&text, "$1").replace("(#)", ""); // Some print the time only of what was slow.
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `str.splitlines`.
fn lines(text: &str) -> impl Iterator<Item = &str> {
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

fn most(one: &Value, other: &Map<String, Value>) -> Map<String, Value> {
    let mut all = one.as_object().cloned().unwrap_or_default();
    for (kind, number) in other {
        let held = all.get(kind).and_then(Value::as_i64).unwrap_or(0);
        all.insert(kind.clone(), held.max(number.as_i64().unwrap_or(0)).into());
    }
    all
}

/// {line: [times seen, {kind: highest number}, the lines as printed]}
pub fn problems(text: &str, cwd: &Path) -> Value {
    let cwd = cwd.to_string_lossy();
    let mut found = Map::new();
    for line in lines(&ANSI.replace_all(text, "")) {
        let fine = || FINE.is_match(line) || PASSED.is_match(line) && !line.contains("FAIL");
        let failed = || !matches(&FAILED, line, |found| found.name("word").is_some_and(|word| follows(line, word.start(), "due to test "))).is_empty();
        if !PROBLEM.is_match(line) || !(failed() || !fine()) {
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
    Value::Object(found)
}

/// The problems in ours that theirs does not have, or has fewer of.
fn added(ours: &Value, theirs: &Value) -> Vec<String> {
    let mut new = Vec::new();
    for (key, entry) in ours.as_object().into_iter().flatten() {
        let old = &theirs[key.as_str()];
        let more = entry[0].as_i64() > Some(old[0].as_i64().unwrap_or(0))
            || entry[1].as_object().into_iter().flatten().any(|(kind, count)| count.as_i64() > Some(old[1][kind.as_str()].as_i64().unwrap_or(0)));
        if more {
            let lines = strings(&entry[2]);
            let before = strings(&old[2]);
            let fresh: Vec<String> = lines.iter().filter(|line| !before.contains(line)).cloned().collect();
            new.extend(if fresh.is_empty() { lines.into_iter().take(1).collect() } else { fresh });
        }
    }
    new
}

fn strings(list: &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(|each| each.as_str().map(String::from)).collect()
}

/// Each once, the first of it.
fn once(all: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    all.into_iter().filter(|each| seen.insert(each.clone())).collect()
}

/// The first line of each problem.
pub fn firsts(found: &Value) -> impl Iterator<Item = &str> {
    found.as_object().into_iter().flatten().filter_map(|(_, entry)| entry[2][0].as_str())
}

/// The problems main is known to have. One seen before other work landed still counts if none of that touched these files
/// or the check: was it repaired since, then this change has the repair too.
fn known_problems(repo: &Repo, book: &Value, files: &[String], base: &str) -> Result<Value> {
    let caller = repo.caller;
    let mut fits: BTreeMap<String, bool> = BTreeMap::from([(base.to_string(), true)]);
    let mut known = Map::new();
    for (key, entry) in book["known"]["problems"].as_object().into_iter().flatten() {
        let at = entry[3].as_str().unwrap_or("");
        if !fits.contains_key(at) {
            let mut fit = false;
            if copies::within(caller, at, base, &repo.home)? {
                let since = repo::names(caller, &["diff", "--name-only", at, base], &repo.home)?;
                fit = !since.iter().any(|name| files.contains(name)) && !rules_changed(repo, at, base, &since)?;
            }
            fits.insert(at.to_string(), fit);
        }
        if fits[at] {
            known.insert(key.clone(), json!([entry[0], entry[1], entry[2]]));
        }
    }
    Ok(Value::Object(known))
}

fn folder_of(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn base_name(name: &str) -> &str {
    name.rsplit_once('/').map_or(name, |(_, last)| last)
}

/// The changed files that decide how work is checked: the settings, the scripts they name, and what lies beside those scripts.
pub fn checking_files(repo: &Repo, files: &[String]) -> Result<Vec<String>> {
    let config = repo.config().clone();
    let both = format!("{} {}", config.check, config.daily);
    let mut words: Vec<&str> = SPLIT.split(&both).map(|word| word.trim_matches(['\'', '"'])).map(|word| word.strip_prefix("./").unwrap_or(word)).collect();
    if SCRIPTED.is_match(&words.join(" ")) {
        // The command itself is written in these.
        words.extend(files.iter().map(String::as_str).filter(|name| ["makefile", "gnumakefile", "justfile", "package.json"].contains(&base_name(name).to_lowercase().as_str())));
    }
    let mut beside = HashSet::new();
    for word in &words {
        let folder = folder_of(word);
        if !folder.is_empty() && repo::git_fine(repo.caller, &["cat-file", "-t", &format!("{}:{word}", repo.main)], &repo.home)?.stdout.trim_ascii() == b"blob" {
            beside.insert(folder);
        }
    }
    Ok(files.iter().filter(|name| *name == CONFIG || words.contains(&name.as_str()) || beside.contains(folder_of(name))).cloned().collect())
}

/// Whether work is checked in another way since. Other settings, such as the number of workers, change no result.
pub fn rules_changed(repo: &Repo, old: &str, new: &str, files: &[String]) -> Result<bool> {
    let check = |at: &str| -> Result<Option<Value>> {
        let shown = repo::git_fine(repo.caller, &["show", &format!("{at}:{CONFIG}")], &repo.home)?;
        Ok(repo::parse_config(&String::from_utf8_lossy(&shown.stdout))?.get("check").cloned())
    };
    for name in checking_files(repo, files)? {
        if name != CONFIG || check(old)? != check(new)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// One sentence when what runs below this process, in this copy, costs too much.
pub fn wasting(repo: &Repo, cwd: &Path, pid: i32, tests: bool) -> Option<String> {
    waste::below(pid, cwd, repo.home.parent().unwrap_or(&repo.home), tests)
}

/// The check is never stopped, or nothing would land. The lead gets one step: repair it.
pub fn repair_optimized(repo: &Repo, why: &str) -> Result<()> {
    let text = format!("The check or the daily check makes an optimized build, and there are {}. Seen: {why}", waste::OPTIMIZED);
    repo.change(|book| {
        repo::fault_task(book, "optimized check", &text);
        Ok(())
    })
}

/// The project's check. {files} is every changed name, deleted ones too, in as many runs as the shell can take.
fn check_command(repo: &Repo, task: &Value, config: &Config, files: &[String], cwd: &Path, log: &str) -> Result<(i32, String, f64)> {
    let command = &config.check;
    let minutes = config.timeout_minutes as f64;
    let mut groups: Vec<Vec<String>> = vec![Vec::new()];
    let mut size = 0;
    if command.contains("{files}") {
        for name in files {
            let word = repo::quote(name);
            if size + word.chars().count() > 90_000 {
                groups.push(Vec::new());
                size = 0;
            }
            size += word.len() + 1;
            groups.last_mut().into_iter().for_each(|group| group.push(word.clone()));
        }
    }
    let log = repo.home.join("logs").join(log);
    let (mut code, mut text, mut took) = (0, String::new(), 0.0);
    let mut seen = None;
    for group in &groups {
        // Only noted.
        let mut look = |pid| {
            seen = seen.take().or_else(|| wasting(repo, cwd, pid, false));
            None
        };
        let (one, said, seconds) = run(repo.caller, &command.replace("{files}", &group.join(" ")), cwd, minutes, &log, task.id(), Some(&mut look))?;
        code = if code != 0 { code } else { one };
        text.push_str(&said);
        took += seconds;
    }
    if groups.len() > 1 {
        fs::write(&log, &text)?;
    }
    if let Some(why) = seen {
        repair_optimized(repo, &why)?;
    }
    Ok((code, text, took))
}

/// None when the change adds no problem that main does not already have, else what it broke. May end with `Later`.
pub fn check(repo: &Repo, task: &Value, files: &[String], cwd: &Path, base: &str) -> Result<Option<String>> {
    let caller = repo.caller;
    let mut config = repo.config().clone();
    let repair = repo::repairing(&repo.read()?, task);
    if repair && cwd.join(CONFIG).is_file() {
        // It may have to change the check itself. The judge is told.
        config = Config::default().with(&repo::read_config(&cwd.join(CONFIG))?);
    }
    remark(repo, task, if config.check.is_empty() { "This project has no check, so nothing was tested." } else { "" }, false)?;
    if config.check.is_empty() {
        return Ok(None);
    }
    let log = format!("check-{}.log", task.id()); // By task, so it is still there when the next one is built in the same copy.
    let before: BTreeSet<String> = repo::dirty(caller, cwd, &[])?.into_iter().collect();
    let state = fingerprint(caller, cwd, &before.iter().cloned().collect::<Vec<_>>())?;
    let usual = usual_seconds(repo)?;
    let how_long = if usual > 90.0 { format!(", usually {:.0} min", usual / 60.0) } else { String::new() };
    caller.warn(format!("agent task: running the project's check{how_long}"));
    let (code, text, took) = remember_made(repo, task, cwd, &before, || check_command(repo, task, &config, files, cwd, &log))?;
    repo.change(|book| {
        if code == 0 && book.list("events").iter().any(|each| each.str("kind") == "check" && each.str("state") == state && each.is("code")) {
            repo::event(book, "flaky", json!({}));
        }
        repo::event(book, "check", json!({"seconds": took, "code": code, "state": state}));
        Ok(())
    })?;
    if code == 0 {
        return Ok(None);
    }
    let ours = problems(&text, cwd);
    let nothing_new = format!("{} already fails its own check. This adds no new problem, but the check did not show that it works.", repo.main);
    let differs = |other: Option<i64>| match other {
        Some(other) if other != code as i64 => format!(" It ended with exit {code} here and {other} on {}: did it stop early?", repo.main),
        _ => String::new(),
    };
    let names_one = |found: &Value| firsts(found).any(|line| !PASSED_ON.is_match(line));
    let named = names_one(&ours);
    let crashed = code < 0 || (128 < code && code < 160); // Stopped by a signal, so the rest of the check did not run.

    let all_known = || -> Result<bool> {
        let book = repo.read()?;
        let known = known_problems(repo, &book, files, base)?;
        if !named || crashed || code == TIMED_OUT || CANNOT_RUN.contains(&code) || !added(&ours, &known).is_empty() {
            return Ok(false);
        }
        remark(repo, task, &format!("{nothing_new}{}", differs(book["known"]["code"].as_i64())), false)?;
        Ok(true)
    };

    if all_known()? {
        return Ok(None);
    }
    // Is it ours, or was main already like this?
    let held = repo.lock("base", "", Some(task))?;
    if all_known()? {
        return Ok(None); // Another worker found out meanwhile.
    }
    let clean = repo.slot("base");
    copies::prepare(repo, &clean, base, false)?;
    caller.warn("agent task: the check failed. Checking whether main fails the same way");

    let on_main = |again: &[String]| -> Result<(i32, String)> {
        for name in again {
            // Or `make` would not build them again there, and say nothing of their old warnings.
            touch(&clean.join(name), false);
        }
        let (mut code_main, mut text_main) = (0, String::new());
        for choice in 0..2 {
            // A name that only the change has would make main look broken.
            let old = if config.check.contains("{files}") { stand_ins(caller, &clean, files, choice)? } else { files.to_vec() };
            if !old.is_empty() || CANNOT_RUN.contains(&code) {
                (code_main, text_main, _) = check_command(repo, task, &config, &old, &clean, "check-main.log")?;
            }
            if !old.iter().any(|name| !files.contains(name) && text_main.contains(name.as_str())) {
                break; // Otherwise the stand-in has problems of its own, which could hide those of the new file.
            }
        }
        Ok((code_main, text_main))
    };

    let (mut code_main, mut text_main) = on_main(files)?;
    let blamed = if code_main != 0 && code_main != TIMED_OUT { added(&ours, &problems(&text_main, &clean)) } else { Vec::new() };
    if !blamed.is_empty() && blamed.iter().all(|line| WARNING.is_match(line) && !files.iter().any(|name| line.contains(base_name(name)))) {
        // Only warnings elsewhere: maybe this copy built what was built there before.
        (code_main, text_main) = on_main(&repo::names(caller, &["ls-files"], &clean)?)?;
    }
    drop(held);
    let theirs = problems(&text_main, &clean);
    let new = added(&ours, &theirs);
    if code_main == TIMED_OUT {
        let text = format!(
            "The check does not finish within {} minutes, even on {}, so nothing can be checked. Make it faster, or test only what {{files}} can affect.",
            repo.config().timeout_minutes,
            repo.main
        );
        needs_repair(repo, task, "slow check", text)?;
    } else if CANNOT_RUN.contains(&code_main) || code_main != 0 && cannot_start(&text_main) {
        // The worker may have installed in its copy what is missing there.
        let text = format!(
            "The check cannot run in a fresh copy of {}, so nothing can be checked: {}\nLet the `check` in {CONFIG} first install or build what git does not hold.",
            repo.main,
            repo::short(&copies::tail(&text_main, 2), 200)
        );
        needs_repair(repo, task, "check cannot run", text)?;
    } else if code_main != 0 {
        // A repair's new check may only need what main does not have yet. That is no fault of main.
        if config.check == repo.config().check {
            let first = firsts(&theirs).next().map_or_else(|| copies::tail(&text_main, 1), String::from);
            repo.change(|book| {
                repo::event(book, "main fails", json!({"text": repo::short(&first, 200)}));
                note_main(&mut book["known"], code_main, &theirs, base);
                Ok(())
            })?;
        }
        if new.is_empty() && code != TIMED_OUT && !(crashed && code != code_main) {
            let alike = |output: &str, folder: &Path| lines(output).map(|line| same_words(line, &folder.to_string_lossy())).collect::<Vec<_>>();
            if named || alike(&text, cwd) == alike(&text_main, &clean) {
                remark(repo, task, &format!("{nothing_new}{}", differs(Some(code_main as i64))), false)?;
                return Ok(None);
            }
            if !names_one(&theirs) {
                // Else what is unnamed here, such as a wrong format, is new.
                let text = format!(
                    "{} fails its own check without naming a problem, so new problems cannot be told from old ones. It ends with: {}",
                    repo.main,
                    repo::short(&copies::tail(&text_main, 2), 200)
                );
                needs_repair(repo, task, "main fails", text)?;
            }
        }
    }
    let wrote = rewritten(caller, cwd, &before)?;
    let put_back = match wrote.is_empty() {
        true => String::new(),
        false => {
            let folder = copies::set_apart(repo, task, cwd, &wrote)?;
            format!(
                "\nThese changed while the check ran, and were put back: {}. The new versions are in {}",
                wrote[..wrote.len().min(10)].join(", "),
                folder.display()
            )
        }
    };
    let telling: &[String] = if new.iter().all(|line| PASSED_ON.is_match(line)) { &[] } else { &new };
    let mut shown = telling.iter().take(20).map(|line| format!("  {}", line.chars().take(220).collect::<String>())).collect::<Vec<_>>().join("\n");
    if shown.is_empty() {
        shown = copies::tail(&text, 12);
    }
    Ok(Some(format!("{shown}\nEverything: {}{put_back}{}", repo.home.join("logs").join(&log).display(), tell_made(repo, task)?)))
}

/// Keeps what main fails with, for those who come next.
fn note_main(known: &mut Value, code: i32, theirs: &Value, base: &str) {
    known["code"] = code.into();
    if !known["problems"].is_object() {
        known["problems"] = json!({});
    }
    let Some(problems) = known["problems"].as_object_mut() else { return };
    for (key, entry) in theirs.as_object().into_iter().flatten() {
        let old = problems.shift_remove(key).filter(|old| old.as_array().and_then(|old| old.last()).and_then(Value::as_str) == Some(base));
        let old = old.unwrap_or_else(|| json!([0, {}, []]));
        let counts = entry[1].as_object().cloned().unwrap_or_default();
        let mut lines = once(strings(&old[2]).into_iter().chain(strings(&entry[2])));
        lines.truncate(20);
        let times = entry[0].as_i64().max(old[0].as_i64());
        problems.insert(key.clone(), json!([times, most(&old[1], &counts), lines, base]));
    }
    let at = |entry: &Value| entry.as_array().and_then(|entry| entry.last()).and_then(Value::as_str).unwrap_or("").to_string();
    let recent = once(problems.values().map(at));
    let recent = &recent[recent.len().saturating_sub(10)..];
    let old: Vec<String> = problems.iter().filter(|(_, entry)| !recent.contains(&at(entry))).map(|(key, _)| key.clone()).collect();
    for key in old {
        problems.shift_remove(&key);
    }
}

/// A tool that is not installed says so in a few lines. A long output that mentions it comes from a check that did run.
fn cannot_start(text: &str) -> bool {
    MISSING.is_match(text) && !RAN.is_match(text) && lines(text).count() < 25
}

/// The names main has. For a new file, the nearest one of its kind, so that main's check does the same steps.
fn stand_ins(caller: &Caller, clean: &Path, files: &[String], choice: usize) -> Result<Vec<String>> {
    let there = |name: &str| clean.join(name).symlink_metadata().is_ok();
    if files.iter().all(|name| there(name)) {
        return Ok(files.to_vec());
    }
    let suffix = |name: &str| Path::new(name).extension().map_or(String::new(), |end| format!(".{}", end.to_string_lossy()));
    // (folder, suffix), then the suffix alone, then any.
    let mut kinds: BTreeMap<(Option<String>, Option<String>), Vec<String>> = BTreeMap::new();
    for name in repo::names(caller, &["ls-files"], clean)? {
        let kind = suffix(&name);
        for place in [(Some(folder_of(&name).to_string()), Some(kind.clone())), (None, Some(kind)), (None, None)] {
            kinds.entry(place).or_default().push(name.clone());
        }
    }
    let found = files.iter().filter_map(|name| {
        if there(name) {
            return Some(name.clone());
        }
        let kind = suffix(name);
        let mut folder = folder_of(name).to_string();
        while !folder.is_empty() && !kinds.contains_key(&(Some(folder.clone()), Some(kind.clone()))) {
            folder = folder_of(&folder).to_string();
        }
        let near = kinds.get(&(Some(folder), Some(kind.clone()))).or_else(|| kinds.get(&(None, Some(kind)))).or_else(|| kinds.get(&(None, None)))?;
        // `list[-choice]`: the first, or the last.
        if choice == 0 { near.first() } else { near.last() }.cloned()
    });
    Ok(once(found.filter(|name| !name.is_empty())))
}

/// The same for the same files, saved or not.
pub fn fingerprint(caller: &Caller, cwd: &Path, unsaved: &[String]) -> Result<String> {
    let mut seen = sha1_smol::Sha1::new();
    seen.update(repo::git(caller, &["rev-parse", "HEAD^{tree}"], cwd)?.as_bytes());
    let mut names: Vec<&String> = unsaved.iter().collect();
    names.sort();
    for name in names {
        seen.update(name.as_bytes());
        let file = cwd.join(name);
        if file.is_file() {
            seen.update(&fs::read(file)?);
        }
    }
    Ok(seen.digest().to_string())
}

/// What `done` and the judge must know about the check.
pub fn remark(repo: &Repo, task: &Value, text: &str, also: bool) -> Result<()> {
    repo.change(|book| {
        let own = repo::find_mut(book, task.id())?;
        let held = if also { own.str("unchecked") } else { "" };
        own["unchecked"] = once([held, text].into_iter().filter(|each| !each.is_empty()).map(String::from)).join(" ").into();
        Ok(())
    })
}

fn joined(old: &Value, key: &str, new: &BTreeSet<String>) -> Value {
    let mut all = new.clone();
    all.extend(old.strs(key).into_iter().map(String::from));
    json!(all)
}

/// New files that a check or proof writes are left out of the work.
fn remember_made<T>(repo: &Repo, task: &Value, cwd: &Path, before: &BTreeSet<String>, what: impl FnOnce() -> Result<T>) -> Result<T> {
    let caller = repo.caller;
    let unseen: HashSet<String> = copies::ignored(caller, cwd)?.into_iter().collect();
    let inside = copies::inside_submodules(caller, cwd)?;
    let done = what();
    // Also when it is stopped from outside, or the next `done` would take these files for the worker's.
    cleaning(|| leave_out(repo, task, cwd, before, &unseen, &inside, done.is_err()))?;
    done
}

fn leave_out(repo: &Repo, task: &Value, cwd: &Path, before: &BTreeSet<String>, unseen: &HashSet<String>, inside: &BTreeSet<(String, String)>, stopped: bool) -> Result<()> {
    let caller = repo.caller;
    let new: BTreeSet<(String, String)> = copies::inside_submodules(caller, cwd)?.difference(inside).cloned().collect();
    if !new.is_empty() {
        copies::hide(caller, cwd, &new)?;
        let mut names: Vec<String> = new.iter().map(|(module, name)| format!("{module}/{name}")).collect();
        names.sort();
        caller.warn(format!(
            "New files that it wrote inside submodules are left out: {}\nPart of the work? `git add -f` them inside the submodule.",
            repo::short(&names.join(", "), 300)
        ));
    }
    let mut made: BTreeSet<String> = repo::dirty(caller, cwd, &[])?.into_iter().filter(|name| !before.contains(name)).collect();
    let hidden: BTreeSet<String> = copies::ignored(caller, cwd)?.into_iter().filter(|name| !unseen.contains(name)).collect();
    let wrote = if made.is_empty() { Vec::new() } else { rewritten(caller, cwd, before)? };
    made.retain(|name| !wrote.contains(name));
    if !made.is_empty() || !hidden.is_empty() {
        repo.change(|book| {
            let own = repo::find_mut(book, task.id())?;
            own["made"] = joined(own, "made", &made);
            own["ignored"] = joined(own, "ignored", &hidden);
            Ok(())
        })?;
    }
    if !wrote.is_empty() && stopped {
        let folder = copies::set_apart(repo, task, cwd, &wrote)?;
        caller.warn(format!(
            "These changed while it ran, and were put back: {}. The new versions are in {}",
            wrote[..wrote.len().min(10)].join(", "),
            folder.display()
        ));
    }
    Ok(())
}

/// Say once which new files will be left out.
pub fn tell_made(repo: &Repo, task: &Value) -> Result<String> {
    let (new, slot) = repo.change(|book| {
        let own = repo::find_mut(book, task.id())?;
        let told: Vec<String> = own.strs("told_made").into_iter().map(String::from).collect();
        let new: Vec<String> = own.strs("made").into_iter().filter(|name| !told.iter().any(|each| each == name)).map(String::from).collect();
        own["told_made"] = json!(told.iter().chain(&new).collect::<Vec<_>>());
        Ok((new, own.text("slot")))
    })?;
    if new.is_empty() {
        return Ok(String::new());
    }
    Ok(format!(
        "\nNew files, written while the check or proof ran: {}\nPart of the work? {} add FILE. Otherwise `done` leaves them out.",
        repo::short(&new.join(", "), 600),
        repo::git_in(&repo.slot(slot))
    ))
}

/// Files that git knows and that changed since.
pub fn rewritten(caller: &Caller, cwd: &Path, before: &BTreeSet<String>) -> Result<Vec<String>> {
    let changed: BTreeSet<String> = repo::names(caller, &["diff", "--name-only", "HEAD"], cwd)?.into_iter().collect();
    Ok(changed.difference(before).cloned().collect())
}

pub fn usual_seconds(repo: &Repo) -> Result<f64> {
    let book = repo.read()?;
    let mut times: Vec<f64> = book
        .list("events")
        .iter()
        .filter(|each| each.str("kind") == "check" && !CANNOT_RUN.contains(&(each.int("code") as i32)))
        .map(|each| each.num("seconds"))
        .collect();
    times.sort_by(f64::total_cmp);
    let times = &times[times.len().saturating_sub(9)..];
    Ok(times.get(times.len() / 2).copied().unwrap_or(0.0))
}

/// This task is finished but cannot be checked. It waits for the repair, and nobody is blamed.
fn needs_repair(repo: &Repo, task: &Value, fault: &str, text: String) -> Result<()> {
    if repo::repairing(&repo.read()?, task) {
        return Ok(()); // Repairs never wait for each other.
    }
    Err(Error::Later(Box::new(Later { task: task.clone(), fault: fault.into(), text })))
}

/// Always an `Err`: the task waits for the repair.
pub fn wait_for_repair(repo: &Repo, task: &Value, fault: &str, text: &str) -> Result<()> {
    let dropped = repo.change(|book| {
        let repair = book.list("tasks").iter().rev().find(|each| each.str("fault") == fault).filter(|each| each.str("state") == "dropped").map(|each| each.id());
        let Some(repair) = repair else { return Ok(false) };
        let said = repo::find(book, task.id())?.str("said").to_string();
        let question = format!("{text} You dropped the repair, task {repair}. This work cannot land without it. Repair it after all, or drop this one too?");
        copies::put_back(repo, book, task, "asking", None, json!({"about": repair, "only": "wish", "put": 0, "finished": said, "question": question}))?;
        Ok(true)
    })?;
    if dropped {
        return stop(format!("{text}\nThe user dropped the repair of that, so the user is asked. Your work is kept. Report and stop."));
    }
    let repair = repo.change(|book| Ok(repo::fault_task(book, fault, text).id()))?;
    repo.change(|book| {
        let said = repo::find(book, task.id())?.str("said").to_string();
        copies::put_back(repo, book, task, "open", Some(repair), json!({"finished": said}))
    })?;
    stop(format!("{text}\nTask {repair} repairs that first. Your work is kept and lands after it. Report and stop."))
}

// ---------------------------------------------------------------- proofs

/// Copies of the pictures a text names, so they stay as they were.
pub fn keep_pictures(repo: &Repo, text: &str, cwd: &Path, label: &str, fresh: &dyn Fn(&Path) -> bool) -> Result<Vec<String>> {
    let folder = repo.home.join("pictures");
    let mut kept = Vec::new();
    for name in once(PICTURE.find_iter(text).map(|found| found.as_str().to_string())) {
        let source = cwd.join(name.strip_prefix("file://").unwrap_or(&name));
        let Ok(found) = source.metadata() else { continue };
        if found.is_file() && fresh(&source) && kept.len() < 6 && found.len() < 30_000_000 {
            fs::create_dir_all(&folder)?;
            let end = source.extension().map_or(String::new(), |end| format!(".{}", end.to_string_lossy().to_lowercase()));
            let target = folder.join(format!("{label}-{}{end}", kept.len() + 1));
            io::copy(&mut File::open(&source)?, &mut File::create(&target)?)?;
            kept.push(target.to_string_lossy().into_owned());
        }
    }
    Ok(kept)
}

/// What this proof would be about: the command, and the content of all that the task changed. Nothing when that cannot be told.
fn proof_of(repo: &Repo, task: &Value, cwd: &Path) -> Result<String> {
    let caller = repo.caller;
    let top = caller.var_os("TMPDIR").map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    let mut folder = top.join("agent-index-XXXXXX").into_os_string().into_encoded_bytes();
    folder.push(0);
    if unsafe { libc::mkdtemp(folder.as_mut_ptr().cast()) }.is_null() {
        return Err(io::Error::last_os_error().into());
    }
    folder.pop();
    let folder = PathBuf::from(<OsString as std::os::unix::ffi::OsStringExt>::from_vec(folder));
    let changed = (|| -> Result<Option<String>> {
        let index = folder.join("index");
        let held = repo::git_file(caller, cwd, "index")?;
        if held.exists() {
            fs::copy(held, &index)?;
        }
        let index = index.to_string_lossy();
        let env = [("GIT_INDEX_FILE", &*index)];
        let made: Vec<String> = task.strs("made").iter().map(|name| format!(":(exclude,literal){name}")).collect();
        let base = repo::git_fine(caller, &["merge-base", &repo.main, "HEAD"], cwd)?;
        let base = String::from_utf8_lossy(&base.stdout).trim().to_string();
        let mut add = vec!["add", "-A", "--", "."];
        add.extend(made.iter().map(String::as_str));
        if base.is_empty() || !repo::git_with(caller, &add, cwd, &env, None)?.status.success() {
            return Ok(None);
        }
        let changed = repo::git_with(caller, &["diff-index", "--cached", "--no-renames", &base], cwd, &env, None)?;
        if !changed.status.success() {
            return Err(Error::Fault(String::from_utf8_lossy(&changed.stderr).trim().to_string()));
        }
        Ok(Some(String::from_utf8_lossy(&changed.stdout).into_owned()))
    })();
    let _ = fs::remove_dir_all(&folder);
    let Some(changed) = changed? else { return Ok(String::new()) };
    let mut about = vec![task.str("proof").to_string()];
    about.extend(lines(changed.trim_end()).map(|line| line.split(' ').skip(1).step_by(2).collect::<Vec<_>>().join(" ")));
    Ok(repo::sha1(about.join("\n").as_bytes()))
}

/// The last run, {} if none.
pub fn last_proof(repo: &Repo, task: &Value) -> Value {
    let file = repo.home.join("logs").join(format!("{}-last.json", task.id()));
    fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_else(|| json!({}))
}

/// The result of the last run, when the same run would only cost time: it went well or takes long, and nothing changed since.
pub fn same_again(repo: &Repo, task: &Value, cwd: &Path) -> Result<Value> {
    let last = last_proof(repo, task);
    if last.get("about").is_some() && (last["shown"]["code"].as_i64() == Some(0) || last.num("seconds") >= long()) {
        let about = proof_of(repo, task, cwd)?;
        if !about.is_empty() && last.str("about") == about {
            return Ok(last);
        }
    }
    Ok(json!({}))
}

/// Run the proof: {code, text, pictures}. Files it creates are remembered, so `done` leaves them out of the work.
/// `cut`: seconds after which it is stopped, 0 for none. Opens the list, so not inside `change`.
pub fn take_proof(repo: &Repo, task: &Value, cwd: &Path, label: &str, again: bool, cut: f64) -> Result<Value> {
    let caller = repo.caller;
    let id = task.id();
    let name = format!("{id}-{label}");
    if !again {
        let last = same_again(repo, task, cwd)?;
        if last.is("shown") {
            let mut shown = last["shown"].clone();
            shown["pictures"] = json!(keep_pictures(repo, &shown.strs("pictures").join(" "), cwd, &name, &|_| true)?);
            return Ok(shown);
        }
    }
    let before: BTreeSet<String> = repo::dirty(caller, cwd, &[])?.into_iter().collect();
    let own = task.is("slot") && cwd == repo.slot(task.text("slot"));
    let began = repo::now();
    let unseen: HashSet<String> = copies::ignored(caller, cwd)?.into_iter().collect();
    let proof = || {
        let timeout = repo.config().timeout_minutes as f64;
        let minutes = if cut > 0.0 { timeout.min(cut / 60.0) } else { timeout };
        let log = repo.home.join("logs").join(format!("{name}.log"));
        // A repair of the check may have to run it all.
        let mut watch = |pid| wasting(repo, cwd, pid, !task.is("fault"));
        run(caller, task.str("proof"), cwd, minutes, &log, id, Some(&mut watch))
    };
    let (code, text, seconds) = if own { remember_made(repo, task, cwd, &before, proof)? } else { proof()? };
    // A reference, or a picture of an earlier run, does not show how it is now. A picture that is itself the work does.
    let mut work = before;
    work.extend(repo::names(caller, &["diff", "--name-only", &repo.main], cwd)?);
    for made in task.strs("made") {
        work.remove(made);
    }
    let work: HashSet<PathBuf> = work.iter().map(|name| cwd.join(name)).collect();
    let fresh = |file: &Path| {
        let written = file.metadata().and_then(|found| found.modified()).ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        written.is_some_and(|at| at.as_secs_f64() > began - 0.05) || work.contains(file)
    };
    let pictures = keep_pictures(repo, &format!("{text} {}", task.str("proof")), cwd, &name, &fresh)?;
    let shown = json!({"code": code, "text": copies::tail(&text, 12), "pictures": pictures});
    if cwd == repo.slot("build") {
        // The next proof there may not lean on this one. A build cache may stay.
        for name in copies::ignored(caller, cwd)?.iter().filter(|name| !unseen.contains(*name)) {
            if !cwd.join(name).join("CACHEDIR.TAG").exists() {
                copies::remove(&cwd.join(name));
            }
        }
    }
    // A measurement takes long on purpose.
    if cut == 0.0 && code != TIMED_OUT && !CANNOT_RUN.contains(&code) && task.str("kind") != "speed" {
        repo.change(|book| {
            repo::event(book, "proof", json!({"seconds": seconds}));
            Ok(())
        })?;
    }
    if own && code != TIMED_OUT {
        // A run that was cut off tells nothing about the whole.
        let mut now = task.clone();
        now["made"] = repo::find(&repo.read()?, id)?.get("made").cloned().unwrap_or_else(|| json!([]));
        let about = proof_of(repo, &now, cwd)?;
        let file = repo.home.join("logs").join(format!("{id}-last.json"));
        fs::write(file, serde_json::to_vec(&json!({"about": about, "seconds": seconds, "shown": shown}))?)?;
    }
    Ok(shown)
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
