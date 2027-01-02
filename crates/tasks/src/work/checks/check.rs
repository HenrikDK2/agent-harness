//! The project's check, compared with main.

use crate::waste;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self};
use std::path::Path;
use std::sync::LazyLock;
use crate::repo::{self, Config, Fields, Repo, CONFIG};
use crate::{cleaning, copies, stop, Caller, Error, Later, Result};
use super::*;

/// What a shell answers when the command itself is missing.
pub(crate) const CANNOT_RUN: [i32; 2] = [126, 127];

pattern!(MISSING, r"(?i)No module named|MODULE_NOT_FOUND|command not found|\bsh: .*: not found|executable file not found|is not recognized");
pattern!(RAN, r"\b(\d+ (passed|failed|tests?)|FAIL|FAILED|PASS)\b");
pattern!(SPLIT, r"[\s;&|]+");
pattern!(SCRIPTED, r"\b(make|just|npm|pnpm|yarn|bun)\b");
pattern!(WARNING, "(?i)warning");
// A tool that was killed, or ended with a number that no program gives for a problem it found. A crash of the code under test
// (abort, segfault) is not among them.
pattern!(pub(crate) DIED, r"signal: (?:9|15)\b|\bexit(?:ed with)? (?:status|code):? (?:137|143|19[3-9]|2[0-4]\d|25[0-5])\b");
// What is printed beside such a death: it says only what could not be done.
pattern!(WITH_IT, r"^(?:error: )?could not compile `[^`]*`(?: \([^)]*\))?$|^\s*Caused by:|^error: command `.*` exited with code \d+$");
// A line is about a place in the code when it begins with the file, as compilers and linters write, or gives a line in it.
pattern!(PLACE, r#"(?i)^\s*(?:(?:error|warning)(?:\[\w+\])?:\s*)?(?:[\w.+@-]*/)*[\w.+@-]+\.\w+(?:[:\s(]|$)|\.\w+(?::|\(|"?,? line )\d"#);

/// Nobody can tell that this is the work's fault: it is neither passed nor blamed, and the lead decides.
pub const DOUBT: &str = "May not be yours: ";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Baseline {
    Exact,
    Older,
    Changed,
}

/// Warnings that still name the same files, even when the check has changed.
struct Warnings<'a> {
    repo: &'a Repo<'a>,
    base: &'a str,
    work: &'a [String],
    tracked: Option<FileNames>,
    changed: BTreeMap<String, Option<FileNames>>,
}

impl<'a> Warnings<'a> {
    fn new(repo: &'a Repo, base: &'a str, work: &'a [String]) -> Self {
        Self { repo, base, work, tracked: None, changed: BTreeMap::new() }
    }

    fn keeps(&mut self, entry: &Value, at: &str) -> Result<bool> {
        let printed = strings(&entry[2]);
        if printed.is_empty() || entry[0].as_u64().is_none_or(|times| times > printed.len() as u64)
            || printed.iter().any(|line| !WARNING.is_match(line) || DIED.is_match(line) || PASSED_ON.is_match(line))
        {
            return Ok(false);
        }
        let repo = self.repo;
        if !self.changed.contains_key(at) {
            let mut changed = None;
            if copies::within(repo.caller, at, self.base, &repo.home)? {
                if self.tracked.is_none() {
                    self.tracked = Some(FileNames::new(repo::names(repo.caller, &["ls-tree", "-r", "--name-only", self.base], &repo.home)?));
                }
                let mut files = repo::names(repo.caller, &["diff", "--name-only", at, self.base], &repo.home)?;
                files.extend_from_slice(self.work);
                files.retain(|file| self.tracked.as_ref().is_some_and(|tracked| tracked.contains(file)));
                changed = Some(FileNames::new(files));
            }
            self.changed.insert(at.into(), changed);
        }
        let (Some(tracked), Some(changed)) = (&self.tracked, &self.changed[at]) else { return Ok(false) };
        let slots = format!("{}/", repo.slots.display());
        Ok(printed.iter().all(|line| {
            // The warning may have been printed in a different copy.
            let mut parts = line.split(&slots);
            let line = parts.next().unwrap_or("").to_string()
                + &parts.map(|part| part.find('/').map_or(part, |at| &part[at..])).collect::<String>();
            tracked.names(&line, tracked) && !changed.names(&line, tracked)
        }))
    }
}

/// Whether these files and the check are still the same.
fn still_holds(repo: &Repo, at: &str, files: &[String], base: &str) -> Result<Baseline> {
    let caller = repo.caller;
    if at == base {
        return Ok(Baseline::Exact);
    }
    if !copies::within(caller, at, base, &repo.home)? {
        return Ok(Baseline::Changed);
    }
    let since = repo::names(caller, &["diff", "--name-only", at, base], &repo.home)?;
    let settings_only = since.iter().all(|name| name == CONFIG);
    if !settings_only && since.iter().any(|name| files.contains(name)) || rules_changed(repo, at, base, &since)? {
        return Ok(Baseline::Changed);
    }
    // Settings such as the number of workers do not change the check.
    Ok(if settings_only { Baseline::Exact } else { Baseline::Older })
}

fn known_problems(repo: &Repo, book: &Value, warnings: &mut Warnings) -> Result<Value> {
    let mut fits = BTreeMap::new();
    let mut known = Map::new();
    for (key, entry) in repo.known(book)["problems"].as_object().into_iter().flatten() {
        let at = entry[3].as_str().unwrap_or("");
        if !fits.contains_key(at) {
            fits.insert(at.to_string(), still_holds(repo, at, warnings.work, warnings.base)?);
        }
        if fits[at] != Baseline::Changed || warnings.keeps(entry, at)? {
            known.insert(key.clone(), json!([entry[0], entry[1], entry[2]]));
        }
    }
    Ok(Value::Object(known))
}

/// Main's earlier runs that still count, as one.
#[derive(Default)]
struct Measured {
    theirs: Value,
    covered: HashSet<String>,
    code: i32,
    /// One saw this tree.
    exact: bool,
}

fn measured(repo: &Repo, warnings: &mut Warnings) -> Result<Option<Measured>> {
    let book = repo.read()?;
    let mut all = Measured { theirs: known_problems(repo, &book, warnings)?, ..Default::default() };
    let mut any = false;
    for run in repo.known(&book)["ran"].as_array().into_iter().flatten() {
        let at = run[0].as_str().unwrap_or("");
        let age = still_holds(repo, at, warnings.work, warnings.base)?;
        if age == Baseline::Changed {
            continue;
        }
        any = true;
        all.exact |= age == Baseline::Exact;
        all.code = match run[1].as_i64().unwrap_or(0) as i32 {
            0 => all.code,
            code => code,
        };
        all.covered.extend(strings(&run[2]));
        merge(&mut all.theirs, &run[3]);
    }
    Ok(any.then_some(all))
}

/// The problems of both, each as often as the one that saw it more.
fn merge(all: &mut Value, more: &Value) {
    if !all.is_object() {
        *all = json!({});
    }
    let Some(all) = all.as_object_mut() else { return };
    for (key, entry) in more.as_object().into_iter().flatten() {
        let old = all.get(key).cloned().unwrap_or_else(|| json!([0, {}, []]));
        let counts = entry[1].as_object().cloned().unwrap_or_default();
        let lines = once(strings(&old[2]).into_iter().chain(strings(&entry[2])));
        all.insert(key.clone(), json!([entry[0].as_i64().max(old[0].as_i64()), most(&old[1], &counts), lines]));
    }
}

/// Combines runs of the same revision before making room for the latest one.
fn note_run(known: &mut Value, base: &str, code: i32, files: &[String], theirs: &Value, main: &str) {
    let mut runs = known["ran"].as_array().cloned().unwrap_or_default();
    let mut found = json!({});
    let mut covered = Vec::new();
    let mut status = 0;
    runs.retain(|run| {
        if run[0].as_str() != Some(base) {
            return true;
        }
        covered.extend(strings(&run[2]));
        merge(&mut found, &run[3]);
        status = run[1].as_i64().filter(|code| *code != 0).unwrap_or(status);
        false
    });
    covered.extend_from_slice(files);
    merge(&mut found, theirs);
    runs.push(json!([base, if code == 0 { status } else { i64::from(code) }, once(covered), found]));
    while runs.len() > 6 {
        let Some(old) = runs.iter().position(|run| run[0].as_str() != Some(main)) else { break };
        runs.remove(old);
    }
    known["ran"] = runs.into();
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
    let commands = format!("{} {} {}", config.check, config.daily, config.again);
    let mut words: Vec<&str> = SPLIT.split(&commands).map(|word| word.trim_matches(['\'', '"'])).map(|word| word.strip_prefix("./").unwrap_or(word)).collect();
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
    let check = |at: &str| -> Result<[Option<Value>; 2]> {
        let shown = repo::git_fine(repo.caller, &["show", &format!("{at}:{CONFIG}")], &repo.home)?;
        let config = repo::parse_config(&String::from_utf8_lossy(&shown.stdout))?;
        Ok(["check", "style"].map(|key| config.get(key).cloned()))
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
        let one = match config.style.as_ref().filter(|_| one != 0) {
            Some(style) => check_status(one, &said, &findings(&said, cwd, Some(style))),
            None => one,
        };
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

/// A check that usually takes longer, in seconds, is not run a second time as a whole.
pub const SLOW: f64 = 180.0;
/// So many problems are asked about by themselves. With more, a check that is not slow is rather run as a whole.
const ASKED: usize = 40;
/// After a slow check: 85 tests failed of which 82 failed on main too, and the 45 beyond the first 40 went back as the work's own.
const ASKED_SLOW: usize = 500;
/// The most that one command takes as arguments, in bytes.
pub(crate) const WORDS: usize = 90_000;

pub fn check_status(code: i32, text: &str, found: &Findings) -> i32 {
    if (1..=128).contains(&code) && code != TIMED_OUT && !CANNOT_RUN.contains(&code) && !found.style.is_empty()
        && found.problems.as_object().is_some_and(Map::is_empty) && !cannot_start(text)
    {
        0
    } else {
        code
    }
}

/// The problems to ask about: those that name no changed file come first, as only they may be somebody else's.
fn doubtful(mut new: Vec<String>, files: &[String], cwd: &Path) -> Vec<String> {
    new.retain(|line| !PASSED_ON.is_match(line) && !DIED.is_match(line) && !WITH_IT.is_match(line));
    new.sort_by_key(|line| names_any(line, files, cwd));
    new.truncate(ASKED_SLOW);
    let mut room = WORDS;
    new.into_iter().take_while(|line| {
        let size = repo::quote(line).len() + 1;
        let fits = size <= room;
        room = room.saturating_sub(size);
        fits
    }).collect()
}

fn again_words(config: &Config, new: &[String], cwd: &Path, most: usize) -> Option<Vec<String>> {
    if !config.again.contains("{problems}") || new.iter().any(|line| DIED.is_match(line) || WITH_IT.is_match(line)) {
        return None;
    }
    let new: Vec<_> = new.iter().filter(|line| !PASSED_ON.is_match(line)).collect();
    if new.is_empty() || new.len() > most {
        return None;
    }
    let cwd = cwd.to_string_lossy();
    let words: Vec<_> = new.into_iter().map(|line| line.replace(&*cwd, "")).collect();
    (words.iter().map(|line| repo::quote(line).len() + 1).sum::<usize>() <= WORDS).then_some(words)
}

fn ask_again(repo: &Repo, task: &Value, config: &Config, words: &[String], cwd: &Path, on_main: bool, some: bool) -> Result<Option<Answers>> {
    let args = words.iter().map(|line| repo::quote(line)).collect::<Vec<_>>().join(" ");
    let command = config.again.replace("{problems}", &args);
    let log = if on_main { "check-main.log".into() } else { format!("check-again-{}.log", task.id()) };
    let log = repo.home.join("logs").join(log);
    let (code, said, seconds) = run(repo.caller, &command, cwd, config.timeout_minutes as f64, &log, task.id(), None)?;
    if on_main {
        repo.change(|book| {
            repo::event(book, "main asked", json!({"task": task.id(), "seconds": seconds, "lines": words.len()}));
            Ok(())
        })?;
    }
    if code < 0 || (129..160).contains(&code) || code == TIMED_OUT || CANNOT_RUN.contains(&code)
        || lines(&said).any(|line| DIED.is_match(line))
    {
        return Ok(None);
    }
    Ok(answers(words, &said, cwd, some))
}

/// None when the change adds no problem that main does not already have, else what it broke, and in `places` the new lines
/// that say where. May end with `Later`.
pub fn check(repo: &Repo, task: &Value, files: &[String], cwd: &Path, base: &str, places: &mut Vec<String>) -> Result<Option<String>> {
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
    let run_ours = || -> Result<(i32, String)> {
        let (code, text, took) = remember_made(repo, task, cwd, &before, false, || check_command(repo, task, &config, files, cwd, &log))?;
        repo.change(|book| {
            if code == 0 && book.list("events").iter().any(|each| each.str("kind") == "check" && each.str("state") == state && each.is("code")) {
                repo::event(book, "flaky", json!({}));
            }
            repo::event(book, "check", json!({"seconds": took, "code": code, "state": state, "task": task.id()}));
            Ok(())
        })?;
        Ok((code, text))
    };
    let (code, text) = run_ours()?;
    let read = |text: &str, path: &Path| findings(text, path, config.style.as_ref());
    let found = if code != 0 || config.style.is_some() { read(&text, cwd) } else { Findings::default() };
    let mut ours = if code == 0 { json!({}) } else { found.problems };
    let nothing_new = format!("{} already fails its own check. This adds no new problem, but the check did not show that it works.", repo.main);
    let differs = |other: Option<i64>| match other {
        Some(other) if other != code as i64 => format!(" It ended with exit {code} here and {other} on {}: did it stop early?", repo.main),
        _ => String::new(),
    };
    let names_one = |found: &Value| firsts(found).any(|line| !PASSED_ON.is_match(line));
    let named = names_one(&ours);
    let crashed = code < 0 || (128 < code && code < 160); // Stopped by a signal, so the rest of the check did not run.

    let mut warnings = Warnings::new(repo, base, files);
    let all_known = |ours: &Value, warnings: &mut Warnings| -> Result<bool> {
        let book = repo.read()?;
        let known = known_problems(repo, &book, warnings)?;
        if !named || crashed || code == TIMED_OUT || CANNOT_RUN.contains(&code) || !added(ours, &known).is_empty() {
            return Ok(false);
        }
        remark(repo, task, &format!("{nothing_new}{}", differs(repo.known(&book)["code"].as_i64())), false)?;
        Ok(true)
    };

    // For `main_is_checked`. A run that may have broken off, or whose input was not what is committed, says nothing later.
    let first = ours.clone();
    let remember = || -> Result<()> {
        if code != 0 && (!named || crashed || code == TIMED_OUT || CANNOT_RUN.contains(&code) || cannot_start(&text) || lines(&text).any(|line| DIED.is_match(line))) {
            return Ok(());
        }
        if !before.is_empty() || !rewritten(caller, cwd, &before)?.is_empty() {
            return Ok(());
        }
        let tree = repo::git(caller, &["rev-parse", "HEAD^{tree}"], cwd)?;
        repo.change(|book| {
            let mut known = repo.known(book);
            known["checked"] = json!({"tree": tree, "check": config.check, "code": code, "files": files, "found": first});
            if let Some(style) = &config.style {
                known["checked"]["style"] = json!(found.style);
                known["checked"]["style_rule"] = style.as_str().into();
            }
            repo.note_known(&known)
        })
    };

    if code == 0 {
        remember()?;
        return Ok(None);
    }

    if all_known(&ours, &mut warnings)? {
        remember()?;
        return Ok(None);
    }
    // A slow check is never run on main as a whole to find out whose a problem is: 32 minutes of one became 72. What may
    // be the computer's is asked once more here, the rest of main, and what nobody answers is the work's own.
    let same_check = config.check == repo.config().check && (!repair || checking_files(repo, files)?.is_empty());
    let can_ask = named && !crashed && code != TIMED_OUT && !CANNOT_RUN.contains(&code);
    let ask_only = can_ask && usual > SLOW && config.again.contains("{problems}");
    if ask_only {
        let known = known_problems(repo, &repo.read()?, &mut warnings)?;
        if let Some(words) = again_words(&config, &doubtful(added(&ours, &known), files, cwd), cwd, ASKED_SLOW) {
            let answer = remember_made(repo, task, cwd, &before, false, || ask_again(repo, task, &config, &words, cwd, false, true))?;
            let passed: HashSet<String> = answer.into_iter().flat_map(|answer| answer.passed).collect();
            if !passed.is_empty() {
                let folder = cwd.to_string_lossy();
                if let Some(left) = ours.as_object() {
                    let passed = |entry: &Value| strings(&entry[2]).iter().all(|line| passed.contains(line.replace(&*folder, "").trim()));
                    ours = left.iter().filter(|(_, entry)| !passed(entry)).map(|(key, entry)| (key.clone(), entry.clone())).collect::<Map<_, _>>().into();
                }
                repo.change(|book| {
                    repo::event(book, "flaky", json!({}));
                    Ok(())
                })?;
                if added(&ours, &known).iter().all(|line| PASSED_ON.is_match(line)) {
                    remark(repo, task, "What failed in the check passed when it was asked again by itself, on the same work.", false)?;
                    return Ok(None);
                }
            }
        }
    }
    // Is it ours, or was main already like this?
    let held = repo.lock("base", "", Some(task))?;
    if all_known(&ours, &mut warnings)? {
        remember()?;
        return Ok(None); // Another worker found out meanwhile.
    }
    let clean = repo.slot("base");
    copies::prepare(repo, &clean, base, false)?;
    caller.warn("agent task: the check failed. Checking whether main fails the same way");

    let full_main = Cell::new(false);
    let on_main = |files: &[String], again: &[String]| -> Result<(i32, String, Vec<String>)> {
        for name in again {
            // Or `make` would not build them again there, and say nothing of their old warnings.
            touch(&clean.join(name), false);
        }
        let (mut code_main, mut text_main) = (0, String::new());
        let mut used = Vec::new();
        for choice in 0..2 {
            // A name that only the change has would make main look broken.
            let old = if config.check.contains("{files}") { stand_ins(caller, &clean, files, choice)? } else { files.to_vec() };
            if choice != 0 && old == used {
                break;
            }
            if !old.is_empty() || CANNOT_RUN.contains(&code) {
                full_main.set(true);
                (code_main, text_main, _) = check_command(repo, task, &config, &old, &clean, "check-main.log")?;
            }
            used = old;
            if !used.iter().any(|name| !files.contains(name) && text_main.contains(name.as_str())) {
                break; // Otherwise the stand-in has problems of its own, which could hide those of the new file.
            }
        }
        Ok((code_main, text_main, once(files.iter().cloned().chain(used))))
    };

    let of_main = || -> Result<(i32, String, Value, Vec<String>)> {
        let (mut code_main, mut text_main, mut covered) = on_main(files, files)?;
        let blamed = if code_main != 0 && code_main != TIMED_OUT { added(&ours, &read(&text_main, &clean).problems) } else { Vec::new() };
        if !blamed.is_empty() && blamed.iter().all(|line| WARNING.is_match(line) && !files.iter().any(|name| line.contains(base_name(name)))) {
            // Only warnings elsewhere: maybe this copy built what was built there before.
            (code_main, text_main, covered) = on_main(files, &repo::names(caller, &["ls-files"], &clean)?)?;
        }
        let theirs = read(&text_main, &clean).problems;
        Ok((code_main, text_main, theirs, covered))
    };
    // Main's run is a measure only as far as it got. It may have broken off where this work would be blamed for a
    // file it did not change: when main names nothing that this run names too, or names trouble of its own while this
    // run blames such a file. Then only what names a changed file is the work's own. With none of that, it waits.
    let elsewhere = |line: &str| !PASSED_ON.is_match(line) && !names_any(line, files, cwd);
    let kept = repo::names(caller, &["ls-files"], &clean)?;
    let untouched = |line: &str| elsewhere(line) && kept.iter().map(|name| base_name(name)).any(|name| name.contains('.') && line.contains(name));
    let astray = |code_main: i32, theirs: &Value| {
        let blamed = added(&ours, theirs);
        let trouble = || theirs.as_object().into_iter().flatten().filter_map(|(key, entry)| Some((ours.get(key).is_some(), entry[2][0].as_str()?))).filter(|(_, line)| !PASSED_ON.is_match(line));
        let none_shared = || !trouble().any(|(shared, _)| shared);
        let own = || trouble().any(|(shared, line)| !shared && elsewhere(line));
        code_main != 0 && code_main != TIMED_OUT && blamed.iter().any(|line| elsewhere(line)) && (none_shared() || own() && blamed.iter().any(|line| untouched(line)))
    };
    // What main's earlier runs already tell is not run again, and only the files they did not see are.
    // A repair may have to change the check itself, and then main's earlier runs say nothing of it. One that did not is
    // held against them like any work: they count only where neither its files nor the check changed since.
    let earlier = if same_check && can_ask { measured(repo, &mut warnings)? } else { None };
    let mut answered = None;
    if can_ask && config.again.contains("{problems}") {
        let mut theirs = match &earlier {
            Some(before) => before.theirs.clone(),
            None => known_problems(repo, &repo.read()?, &mut warnings)?,
        };
        // A replay of one line cannot say how many times the check would have printed it.
        let counted = differences(&ours, &theirs).any(|(entry, old)| {
            strings(&entry[2]).iter().any(|line| !PASSED_ON.is_match(line))
                && (!old.is_null() || entry[0].as_u64().unwrap_or(0) > entry[2].as_array().map_or(0, Vec::len) as u64)
        });
        if ask_only || !counted {
            let new = added(&ours, &theirs);
            let (new, most) = if ask_only { (doubtful(new, files, cwd), ASKED_SLOW) } else { (new, ASKED) };
            if let Some(words) = again_words(&config, &new, cwd, most) {
                let answer = ask_again(repo, task, &config, &words, &clean, true, ask_only)?;
                if let Some(Answers { failed, passed }) = answer {
                    let replies = failed.iter().chain(&passed).map(String::as_str).collect::<Vec<_>>().join("\n");
                    let mut both = theirs.clone();
                    merge(&mut both, &read(&replies, &clean).problems);
                    if ask_only || added(&ours, &both).iter().all(|line| PASSED_ON.is_match(line)) {
                        let failed = read(&failed.join("\n"), &clean).problems;
                        if let Some(first) = firsts(&failed).next().filter(|_| same_check) {
                            main_fails(repo, base, None, &failed, first)?;
                        }
                        if all_known(&ours, &mut warnings)? {
                            remember()?;
                            return Ok(None);
                        }
                        merge(&mut theirs, &failed);
                        if added(&ours, &theirs).iter().any(|line| !PASSED_ON.is_match(line)) {
                            let code = earlier.as_ref().map_or(0, |before| before.code);
                            answered = Some((code, String::new(), theirs));
                        }
                    }
                }
                if answered.is_none() && !ask_only {
                    copies::prepare(repo, &clean, base, false)?;
                }
            }
        }
    }
    if ask_only && answered.is_none() {
        answered = Some((earlier.as_ref().map_or(0, |before| before.code), String::new(), known_problems(repo, &repo.read()?, &mut warnings)?));
    }
    let targeted = answered.is_some();
    let mut told = None;
    if let Some(before) = earlier.filter(|_| !targeted) {
        let whole = !config.check.contains("{files}");
        let new: Vec<String> = added(&ours, &before.theirs).into_iter().filter(|line| !PASSED_ON.is_match(line)).collect();
        let tracked = |name: &String| kept.binary_search(name).is_ok();
        let folders: HashSet<&str> = before.covered.iter().filter(|name| tracked(name)).map(|name| folder_of(name)).collect();
        let unseen = |name: &&String| !whole && !before.covered.contains(*name)
            && (tracked(name) || !folders.contains(folder_of(name)));
        // Each says where in a file of the work: only main's look at that file can speak for main.
        let placed = new.iter().all(|line| PLACE.is_match(line) && names_any(line, files, cwd));
        let asked: Vec<String> = match placed && !before.exact {
            true => files.iter().filter(unseen).filter(|name| new.iter().any(|line| names_any(line, std::slice::from_ref(*name), cwd))).cloned().collect(),
            false => files.iter().filter(unseen).cloned().collect(),
        };
        // A line that names no changed file may come from anything on main: only main as it is now can speak for it.
        let enough = placed || before.exact;
        if enough && (before.exact || !astray(before.code, &before.theirs)) {
            told = Some((before, asked));
        }
    }
    let began = repo::now();
    let mut ran = None;
    let mut reused = answered;
    if let Some((before, asked)) = told {
        let (mut code_main, mut text_main, mut theirs) = (before.code, String::new(), before.theirs);
        if !asked.is_empty() {
            let (code, text, covered) = on_main(&asked, &asked)?;
            let own = read(&text, &clean).problems;
            merge(&mut theirs, &own);
            code_main = if code != 0 { code } else { code_main };
            text_main = text;
            if code != TIMED_OUT && !CANNOT_RUN.contains(&code) {
                ran = Some((covered, code, own));
            }
        }
        if (before.exact || !astray(code_main, &theirs)) && code_main != TIMED_OUT && !CANNOT_RUN.contains(&code_main) {
            reused = Some((code_main, text_main, theirs));
        }
    }
    let narrow = reused.is_some();
    let (code_main, text_main, theirs) = match reused {
        Some(found) => found,
        None => {
            let (mut code_main, mut text_main, mut theirs, mut covered) = of_main()?;
            if astray(code_main, &theirs) {
                (code_main, text_main, theirs, covered) = of_main()?;
            }
            ran = Some((covered, code_main, theirs.clone()));
            (code_main, text_main, theirs)
        }
    };
    if full_main.get() {
        repo.change(|book| {
            repo::event(book, "main checked", json!({"task": task.id(), "seconds": repo::now() - began}));
            Ok(())
        })?;
    }
    let broke = !targeted && astray(code_main, &theirs);
    // Only what was run now is news about main: older findings keep their own age.
    let found = ran.as_ref().map(|(_, _, own)| own.clone());
    if let Some((covered, code, own)) = ran.filter(|_| same_check && !broke && code_main != TIMED_OUT && !CANNOT_RUN.contains(&code_main)) {
        repo.change(|book| {
            let mut known = repo.known(book);
            let main = repo::git(caller, &["rev-parse", &repo.main], &repo.home)?;
            note_run(&mut known, base, code, &covered, &own, &main);
            if main == base && config.style.is_some() && (0..=128).contains(&code) && !cannot_start(&text_main)
                && !lines(&text_main).any(|line| DIED.is_match(line))
            {
                note_style(&mut known, &json!(read(&text_main, &clean).style), config.check.contains("{files}").then_some(&covered));
                list_main(repo, &known)?;
            }
            repo.note_known(&known)
        })?;
    }
    drop(held);
    let mut new = added(&ours, &theirs);
    if broke && !repair {
        new.retain(|line| names_any(line, files, cwd));
    }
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
    } else if broke && new.is_empty() {
        // Its short list is not kept as what main is known to have.
        let how = if narrow { "its recorded run stopped" } else { "twice its run stopped" };
        let said = if text_main.is_empty() { firsts(&theirs).take(3).collect::<Vec<_>>().join("\n") } else { copies::tail(&text_main, 3) };
        let text = format!(
            "{} fails its own check, and {how} short of this one, so what this work broke cannot be told. Main, or this machine, needs repair. Its run says: {}",
            repo.main,
            repo::short(&said, 300)
        );
        needs_repair(repo, task, "main fails", text)?;
    } else if code_main != 0 && !broke && !targeted {
        // A repair's new check may only need what main does not have yet. That is no fault of main.
        if let Some(theirs) = found.as_ref().filter(|_| config.check == repo.config().check) {
            let first = firsts(theirs).next().map_or_else(|| copies::tail(&text_main, 1), String::from);
            main_fails(repo, base, Some(code_main), theirs, &first)?;
        }
        if new.is_empty() && code != TIMED_OUT && !(crashed && code != code_main) {
            let alike = |output: &str, folder: &Path| lines(output).map(|line| same_words(line, &folder.to_string_lossy())).collect::<Vec<_>>();
            if named || alike(&text, cwd) == alike(&text_main, &clean) {
                if code == code_main {
                    remember()?;
                }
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
    // This run may have broken off too. What names files the work did not change, and none that it did, is its own only
    // when a second run says it again. A real problem does, so none is hidden: the work passes only when a whole run does.
    let died = |line: &str| DIED.is_match(line);
    // What one run alone may say: of a file the work did not change, or of a tool that died.
    let passing = |line: &str| untouched(line) || died(line) || WITH_IT.is_match(line);
    let needs_second = new.iter().any(|line| untouched(line) || died(line)) && !crashed && code != TIMED_OUT && !CANNOT_RUN.contains(&code);
    let mut checked_again = ask_only;
    if targeted && needs_second && !ask_only {
        if let Some(words) = again_words(&config, &new, cwd, ASKED) {
            let answer = remember_made(repo, task, cwd, &before, false, || ask_again(repo, task, &config, &words, cwd, false, false))?;
            checked_again = answer.is_some_and(|answer| answer.passed.is_empty());
        }
    }
    if needs_second && !checked_again {
        let (again, said) = run_ours()?;
        let second = read(&said, cwd).problems;
        let both = added(&shared(&ours, &second), &theirs);
        // It ended as main does, got through all that main has too, and has nothing of its own.
        let as_main = again == code_main
            && new.iter().all(|line| passing(line))
            && names_one(&second)
            && added(&second, &theirs).is_empty()
            && added(&shared(&ours, &theirs), &second).is_empty();
        let all = new.len();
        new.retain(|line| !passing(line) || both.contains(line));
        if again != 0 && new.len() < all {
            repo.change(|book| {
                repo::event(book, "flaky", json!({}));
                Ok(())
            })?;
        }
        if again == 0 || as_main {
            remark(repo, task, "The check failed once and then passed on the same work.", false)?;
            return Ok(None);
        }
        if new.is_empty() {
            needs_repair(repo, task, "flaky check", "The check gives another result each time it runs on the same work, so what this work broke cannot be told.".into())?;
        }
    }
    // A tool that died says nothing about the work, unless a problem beside it does.
    let only_died = new.iter().any(|line| died(line)) && new.iter().all(|line| died(line) || PASSED_ON.is_match(line) || WITH_IT.is_match(line));
    if only_died {
        let line = new.iter().find(|line| died(line)).map_or("", String::as_str);
        let end: String = line.chars().skip(line.chars().count().saturating_sub(160)).collect();
        let text = format!("A tool of the check died twice, so this work was not checked. This machine or {} needs repair: {}\n{end}", repo.main, repo::short(line, 120));
        needs_repair(repo, task, "main fails", text)?;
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
        shown = copies::tail(&without_style(&text, config.style.as_ref()), 12);
    }
    let everything = format!("\nEverything: {}{put_back}{}", repo.home.join("logs").join(&log).display(), tell_made(repo, task)?);
    // A file that nobody changed, named in passing, as by the command of a tool that died, says nothing about whose fault it is.
    let mut own = new.iter().filter(|line| !PASSED_ON.is_match(line)).peekable();
    if only_died || own.peek().is_some() && own.all(|line| untouched(line) && !PLACE.is_match(line)) {
        let shown: Vec<String> = new.iter().take(3).map(|line| repo::short(line, 160)).collect();
        return Ok(Some(format!("{DOUBT}{}{everything}", shown.join("\n  "))));
    }
    places.extend(new.iter().filter(|line| PLACE.is_match(line) && !PASSED_ON.is_match(line)).cloned());
    Ok(Some(format!("{shown}{everything}")))
}

/// The project's `quick` command at the hand-in, in the worker's own copy: cheap faults are told while the worker still
/// knows the work, not after a wait in the queue. Only a new problem in a changed file counts, and only one that the
/// common start with main does not have there. Style faults too, though they stop no landing: so no judge meets them.
/// What takes over a minute, or cannot run, lets the work through.
pub fn quick(repo: &Repo, task: &Value, files: &[String], cwd: &Path) -> Result<(Vec<String>, Vec<String>)> {
    let caller = repo.caller;
    let config = Config { check: repo.config().quick.clone(), ..repo.config().clone() };
    if config.check.is_empty() || files.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let minutes = 1.0;
    // Only in the build for tests: less than a minute.
    #[cfg(feature = "for-tests")]
    let minutes = caller.var("AGENT_TEST_MINUTES").parse().unwrap_or(minutes);
    let short = |files: &[String], folder: &Path, log: &str| -> Result<Option<(i32, String)>> {
        let words = files.iter().map(|name| repo::quote(name)).collect::<Vec<_>>().join(" ");
        let log = repo.home.join("logs").join(log);
        let (code, text, _) = run(caller, &config.check.replace("{files}", &words), folder, minutes, &log, task.id(), None)?;
        if code == TIMED_OUT {
            repo.change(|book| {
                repo::event(book, "quick too slow", json!({"task": task.id()}));
                Ok(())
            })?;
        }
        Ok((code >= 0 && !(129..160).contains(&code) && code != TIMED_OUT && !CANNOT_RUN.contains(&code)).then_some((code, text)))
    };
    let before: BTreeSet<String> = repo::dirty(caller, cwd, &[])?.into_iter().collect();
    let mut fixed = Vec::new();
    let mut changed = Vec::new();
    let found = remember_made(repo, task, cwd, &before, false, || {
        let found = short(files, cwd, &format!("quick-{}.log", task.id()))?;
        changed = repo::dirty(caller, cwd, &[])?.into_iter().filter(|name| !before.contains(name)).collect();
        if found.is_some() {
            let own: HashSet<&String> = files.iter().collect();
            fixed = changed.iter().filter(|name| {
                own.contains(*name)
                    && match fs::symlink_metadata(cwd.join(repo::path(name))) {
                        Ok(info) => !info.is_dir(),
                        Err(why) => why.kind() == std::io::ErrorKind::NotFound,
                    }
            }).cloned().collect();
            if !fixed.is_empty() {
                let mut add = vec!["add", "--sparse", "--"];
                add.extend(fixed.iter().map(String::as_str));
                repo::git(caller, &add, cwd)?;
            }
        }
        Ok(found)
    })?;
    let wrote: HashSet<String> = rewritten(caller, cwd, &before)?.into_iter().collect();
    fixed.retain(|name| wrote.contains(name));
    changed.retain(|name| !fixed.contains(name));
    if !changed.is_empty() {
        copies::set_apart(repo, task, cwd, &changed)?;
        let mut reset = vec!["reset", "-q", "HEAD", "--"];
        reset.extend(changed.iter().filter(|name| wrote.contains(*name)).map(String::as_str));
        if reset.len() > 4 {
            repo::git(caller, &reset, cwd)?;
        }
    }
    let Some((_, text)) = found.filter(|(code, _)| *code != 0) else { return Ok((Vec::new(), fixed)) };
    let in_a_file = |line: &String| !PASSED_ON.is_match(line) && !DIED.is_match(line) && names_any(line, files, cwd);
    let read = |text: &str, path: &Path| with_style(text, path, config.style.as_ref());
    let ours = read(&text, cwd);
    if !added(&ours, &json!({})).iter().any(in_a_file) {
        return Ok((Vec::new(), fixed));
    }
    let _held = repo.lock("quick", "", Some(task))?;
    let clean = repo.slot("quick");
    let start = repo::git(caller, &["merge-base", &repo.main, "HEAD"], cwd)?;
    copies::prepare(repo, &clean, &start, false)?;
    let there: Vec<String> = files.iter().filter(|name| clean.join(name).symlink_metadata().is_ok()).cloned().collect();
    let theirs = match there.is_empty() {
        true => json!({}),
        false => short(&there, &clean, "quick-main.log")?.filter(|(code, _)| *code != 0).map_or_else(|| json!({}), |(_, text)| read(&text, &clean)),
    };
    Ok((added(&ours, &theirs).into_iter().filter(in_a_file).collect(), fixed))
}

/// Where the list's folder holds all that main was last seen to fail with.
pub const MAIN_PROBLEMS: &str = "logs/main-problems.txt";

fn main_fails(repo: &Repo, base: &str, code: Option<i32>, theirs: &Value, first: &str) -> Result<()> {
    repo.change(|book| {
        repo::event(book, "main fails", json!({"text": repo::short(first, 200)}));
        let mut known = repo.known(book);
        note_main(&mut known, code, theirs, base);
        repo.note_known(&known)?;
        list_main(repo, &known)
    })
}

/// Keeps what main fails with, for those who come next.
fn note_main(known: &mut Value, code: Option<i32>, theirs: &Value, base: &str) {
    if let Some(code) = code {
        known["code"] = code.into();
    }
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

/// All of it, for whoever repairs main.
fn list_main(repo: &Repo, known: &Value) -> Result<()> {
    let mut listed: Vec<String> = known["problems"].as_object().into_iter().flatten().flat_map(|(_, entry)| strings(&entry[2])).collect();
    let style = main_style(known);
    if !style.is_empty() {
        listed.push(format!("Style faults: {}", style.values().sum::<u64>()));
        listed.extend(style.into_keys().map(String::from));
    }
    fs::create_dir_all(repo.home.join("logs"))?; // A repair can land before anything was checked.
    fs::write(repo.home.join(MAIN_PROBLEMS), listed.join("\n") + "\n")?;
    Ok(())
}

fn main_style(known: &Value) -> BTreeMap<&str, u64> {
    let mut style = BTreeMap::new();
    for (line, count) in [&known["style"], &known["daily_style"]].into_iter().filter_map(Value::as_object).flatten() {
        let held = style.entry(line.as_str()).or_insert(0_u64);
        *held = (*held).max(count.as_u64().unwrap_or(1));
    }
    style
}

pub fn style_count(known: &Value) -> u64 {
    main_style(known).values().sum()
}

fn note_style(known: &mut Value, style: &Value, files: Option<&[String]>) {
    let mut all = Map::new();
    if let Some(files) = files {
        if let Some(old) = known["style"].as_object() {
            let named = FileNames::new(files.to_vec());
            all.extend(old.iter().filter(|(line, _)| !named.names(line, &named)).map(|(line, count)| (line.clone(), count.clone())));
        }
    }
    all.extend(style.as_object().into_iter().flatten().map(|(line, count)| (line.clone(), count.clone())));
    known["style"] = all.into();
}

/// The first book read with a style rule may still call every finding a fault of main.
pub fn use_style(repo: &Repo, book: &mut Value, mut known: Value, style: &Regex) -> Result<()> {
    if known["style_rule"].as_str() == Some(style.as_str()) {
        return Ok(());
    }
    let styled = separate(&mut known["problems"], style);
    let only_style = !styled.is_empty() && firsts(&known["problems"]).next().is_none();
    if let Some(runs) = known["ran"].as_array_mut() {
        for run in runs {
            let styled = separate(&mut run[3], style);
            if !styled.is_empty() && firsts(&run[3]).next().is_none()
                && run[1].as_i64().is_some_and(|code| (1..=125).contains(&code) && code != i64::from(TIMED_OUT))
            {
                run[1] = 0.into();
            }
        }
    }
    book.list_mut("events").retain(|event| event.str("kind") != "main fails" || !is_style(style, event.str("text")));
    let mut retired = HashSet::new();
    for task in book.list_mut("tasks").iter_mut().filter(|task| task.str("fault") == "main fails" && matches!(task.str("state"), "open" | "asking")) {
        let words = task.strs("words");
        let named = words.iter().flat_map(|words| words.lines()).filter_map(|line| line.trim().strip_prefix("First: ").or_else(|| line.split_once(". First: ").map(|(_, first)| first)));
        let named: Vec<_> = named.collect();
        if !named.is_empty() && named.iter().all(|line| is_style(style, line))
            || only_style && words.iter().any(|words| words.contains("All of them:"))
        {
            retired.insert(task.id());
            task["state"] = "dropped".into();
            task["style_only"] = true.into();
            repo::closed(task);
        }
    }
    if !retired.is_empty() {
        for task in book.list_mut("tasks") {
            task.list_mut("needs").retain(|need| !retired.contains(&need.as_i64().unwrap_or_default()));
        }
    }
    if only_style {
        known["code"] = 0.into();
    }
    if !styled.is_empty() {
        let mut all = known["style"].as_object().cloned().unwrap_or_default();
        all.extend(styled.into_iter().map(|(line, count)| (line, count.into())));
        known["style"] = all.into();
        list_main(repo, &known)?;
    }
    known["style_rule"] = style.as_str().into();
    repo.note_known(&known)
}

/// A daily run speaks for the landing check only when it runs the same command.
pub fn note_daily(repo: &Repo, book: &mut Value, base: &str, cwd: &Path, config: &Config, code: i32, text: &str, found: &Findings) -> Result<()> {
    let mut known = repo.known(book);
    if !(0..=128).contains(&code) || code == TIMED_OUT || CANNOT_RUN.contains(&code)
        || cannot_start(text) || lines(text).any(|line| DIED.is_match(line))
    {
        return Ok(());
    }
    let names_problem = code == 0 || firsts(&found.problems).any(|line| !PASSED_ON.is_match(line));
    if config.style.is_none() && (config.check.is_empty() || !names_problem) {
        return Ok(());
    }
    let files = if config.check.contains("{files}") { repo::names(repo.caller, &["ls-files"], cwd)? } else { Vec::new() };
    let words = files.iter().map(|name| repo::quote(name)).collect::<Vec<_>>().join(" ");
    let same = words.len() < 90_000 && config.check.replace("{files}", &words) == config.daily;
    if (!same && config.style.is_none()) || repo::git(repo.caller, &["rev-parse", &repo.main], cwd)? != base {
        return Ok(());
    }
    let checked = same && names_problem && repo::git(repo.caller, &["rev-parse", "HEAD"], cwd)? == base
        && rewritten(repo.caller, cwd, &BTreeSet::new())?.is_empty();
    if checked {
        let found = if code == 0 { &json!({}) } else { &found.problems };
        note_run(&mut known, base, code, &files, found, base);
        if code != 0 && config.style.is_some() {
            note_main(&mut known, Some(code), found, base);
        }
    }
    if config.style.is_some() && (names_problem || !found.style.is_empty()) {
        known[if checked { "style" } else { "daily_style" }] = json!(found.style);
        if checked {
            known["daily_style"] = Value::Null;
        }
        list_main(repo, &known)?;
        clean_up_style(repo, book, cwd, main_style(&known))?;
    }
    repo.note_known(&known)
}

fn clean_up_style(repo: &Repo, book: &mut Value, cwd: &Path, style: BTreeMap<&str, u64>) -> Result<()> {
    const HANDFUL: u64 = 5;
    if style.values().sum::<u64>() < HANDFUL
        || book.list("tasks").iter().any(|task| task.is("style_cleanup") && !matches!(task.str("state"), "accepted" | "dropped"))
    {
        return Ok(());
    }
    let files = repo::names(repo.caller, &["ls-files"], cwd)?;
    let files = style_files(&style, &files);
    let words = format!("Clean up the style faults on {}.", repo.main);
    let mut brief = format!(
        "Goal: {words} Split by meaning, change no behaviour, and raise no limit.\nGood: Run the daily check again to show which faults are gone and that the tests still pass.\nAll findings: {}",
        repo.home.join(MAIN_PROBLEMS).display()
    );
    if !files.is_empty() {
        brief += &format!("\nFiles with the most faults first:\n{}", files.join("\n"));
    }
    let behind: Vec<_> = book.list("tasks").iter().filter(|task| !matches!(task.str("state"), "accepted" | "dropped")).map(Fields::id).collect();
    repo::new_task(book, &words, "", false, json!({"kind": "fix", "style_cleanup": true, "brief": brief, "behind": behind}));
    Ok(())
}

/// Work landed, with the list locked. Where main is now file for file what a passing run checked, what that run found is
/// what main has, and no run of main has to say it again. It found nothing that main was not known to have before.
pub fn main_is_checked(repo: &Repo, book: &Value, repair: bool, files: &[String]) -> Result<()> {
    let mut known = repo.known(book);
    let main = repo::git(repo.caller, &["rev-parse", &repo.main], &repo.home)?;
    let tree = repo::git(repo.caller, &["rev-parse", &format!("{main}^{{tree}}")], &repo.home)?;
    let mut checked = None;
    if known["checked"]["tree"].as_str() == Some(&tree) {
        let config = repo.settings()?;
        if known["checked"]["check"].as_str() == Some(&config.check)
            && known["checked"]["style_rule"].as_str() == config.style.as_ref().map(Regex::as_str)
        {
            checked = known.as_object_mut().and_then(|known| known.shift_remove("checked"));
        }
    }
    if !repair && checked.is_none() {
        return Ok(());
    }
    if repair {
        let mut warnings = Warnings::new(repo, &main, files);
        let mut kept = Map::new();
        for (key, entry) in known["problems"].as_object().into_iter().flatten() {
            if warnings.keeps(entry, entry[3].as_str().unwrap_or(""))? {
                kept.insert(key.clone(), entry.clone());
            }
        }
        let style = ["style", "daily_style", "style_rule"].map(|key| (key, known[key].clone()));
        known = if kept.is_empty() { json!({}) } else { json!({"problems": kept}) };
        for (key, value) in style.into_iter().filter(|(_, value)| !value.is_null()) {
            known[key] = value;
        }
    }
    if let Some(checked) = checked {
        let code = checked["code"].as_i64().unwrap_or(0) as i32;
        if checked["files"].is_array() {
            note_run(&mut known, &main, code, &strings(&checked["files"]), &checked["found"], &main);
        }
        if code != 0 {
            note_main(&mut known, Some(code), &checked["found"], &main);
        }
        if checked["style"].is_object() {
            let covered = strings(&checked["files"]);
            let partial = checked["check"].as_str().is_some_and(|check| check.contains("{files}"));
            note_style(&mut known, &checked["style"], partial.then_some(&covered));
        }
        if (code != 0 || checked["style"].is_object()) && !repair {
            list_main(repo, &known)?;
        }
    }
    if repair {
        list_main(repo, &known)?;
    }
    repo.note_known(&known)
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
    // Prefer a file in the same folder, of the same kind if possible.
    let mut kinds: BTreeMap<(Option<String>, Option<String>), Vec<String>> = BTreeMap::new();
    for name in repo::names(caller, &["ls-files"], clean)? {
        let kind = suffix(&name);
        let folder = folder_of(&name).to_string();
        for place in [(Some(folder.clone()), Some(kind.clone())), (Some(folder), None), (None, Some(kind)), (None, None)] {
            kinds.entry(place).or_default().push(name.clone());
        }
    }
    let found = files.iter().filter_map(|name| {
        if there(name) {
            return Some(name.clone());
        }
        let kind = suffix(name);
        let mut folder = folder_of(name);
        let mut near = kinds.get(&(Some(folder.to_string()), Some(kind.clone())));
        while near.is_none() && !folder.is_empty() {
            near = kinds.get(&(Some(folder.to_string()), None));
            if near.is_none() {
                folder = folder_of(folder);
                near = kinds.get(&(Some(folder.to_string()), Some(kind.clone())));
            }
        }
        let near = near.or_else(|| kinds.get(&(None, Some(kind)))).or_else(|| kinds.get(&(None, None)))?;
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
/// `beside`: the worker may go on meanwhile, as with a proof of its own.
pub(super) fn remember_made<T>(repo: &Repo, task: &Value, cwd: &Path, before: &BTreeSet<String>, beside: bool, what: impl FnOnce() -> Result<T>) -> Result<T> {
    let caller = repo.caller;
    let unseen: HashSet<String> = copies::ignored(caller, cwd)?.into_iter().collect();
    let inside = copies::inside_submodules(caller, cwd)?;
    let done = what();
    // Also when it is stopped from outside, or the next `done` would take these files for the worker's.
    cleaning(|| leave_out(repo, task, cwd, before, &unseen, &inside, done.is_err(), beside))?;
    done
}

#[allow(clippy::too_many_arguments)]
fn leave_out(repo: &Repo, task: &Value, cwd: &Path, before: &BTreeSet<String>, unseen: &HashSet<String>, inside: &BTreeSet<(String, String)>, stopped: bool, beside: bool) -> Result<()> {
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
    if !wrote.is_empty() && stopped && beside {
        caller.warn(not_moved(repo, task, cwd, &wrote)?);
    } else if !wrote.is_empty() && stopped {
        let folder = copies::set_apart(repo, task, cwd, &wrote)?;
        caller.warn(format!(
            "These changed while it ran, and were put back: {}. The new versions are in {}",
            wrote[..wrote.len().min(10)].join(", "),
            folder.display()
        ));
    }
    Ok(())
}

/// The worker goes on while a proof runs, so nobody can tell which of the two changed these. They stay, and `done` asks
/// about those that nobody touched since. What to say of them.
pub fn not_moved(repo: &Repo, task: &Value, cwd: &Path, wrote: &[String]) -> Result<String> {
    let now = crate::landing::blobs(repo.caller, cwd, wrote)?;
    repo.change(|book| {
        let own = repo::find_mut(book, task.id())?;
        let mut beside = own.get("beside").and_then(Value::as_object).cloned().unwrap_or_default();
        beside.extend(now);
        own["beside"] = beside.into();
        Ok(())
    })?;
    Ok(beside(cwd, wrote))
}

/// The words for it, with what undoes it.
pub fn beside(cwd: &Path, names: &[String]) -> String {
    let all: Vec<String> = names.iter().map(|name| repo::quote(name)).collect();
    format!("Changed while a proof ran, by you or by the proof: {0}. They stay as they are. Not yours? {1} checkout HEAD -- {0}", all.join(" "), repo::git_in(cwd))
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

fn ask_lead(repo: &Repo, task: &Value, text: &str) -> Result<()> {
    let question = format!(
        "{DOUBT}{text}\nDid the work cause this? Then tell it so: agent task tell {} \"DECISION\". If not, remove the cause first, then tell it to go on.",
        task.id()
    );
    repo.change(|book| {
        let said = repo::find(book, task.id())?.str("said").to_string();
        copies::put_back(repo, book, task, "asking", None, json!({"about": null, "only": "", "put": 0, "finished": said, "question": question}))
    })?;
    stop(format!("{question}\nThe lead is asked. Your work is kept. Report and stop."))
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
    let book = repo.read()?;
    let repairs = book.list("tasks").iter().filter(|each| each.str("fault") == fault && !matches!(each.str("state"), "accepted" | "dropped")).map(|each| each.id()).collect();
    // What a repair was put behind cannot wait for it, or each would wait for the other.
    if fault == DOUBT || repo::with_before(&book, repairs)?.contains(&task.id()) {
        return ask_lead(repo, task, text);
    }
    let dropped = repo.change(|book| {
        let repair = book.list("tasks").iter().rev().find(|each| each.str("fault") == fault && !each.is("style_only")).filter(|each| each.str("state") == "dropped").map(|each| each.id());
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
        let own = repo::find(book, task.id())?;
        let (said, place) = (own.str("said").to_string(), own.get("queued").cloned().unwrap_or(Value::Null));
        copies::put_back(repo, book, task, "open", Some(repair), json!({"finished": said, "place": place}))
    })?;
    stop(format!("{text}\nTask {repair} repairs that first. Your work is kept and lands after it. Report and stop."))
}
