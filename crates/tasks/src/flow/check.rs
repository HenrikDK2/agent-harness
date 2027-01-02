//! The project's check on a worker's copy. Only what main does not already fail with counts, and style never does.

use serde_json::{json, Value};
use std::path::Path;

use crate::checks::{added, answers, bare, findings, firsts, is_style, run, Findings, CANNOT_RUN, DIED, TIMED_OUT, WORDS};
use crate::copies::{prepare, tail};
use crate::repo::{event, git_fine, names, quote, Config, Fields, Repo};
use crate::{stop, Result};

/// What main last failed with, by its commit and the files that were looked at.
const KNOWN: &str = "main-check.json";
/// So many lines of what is new are printed.
const SHOWN: usize = 40;
/// A failure that names no fault is known by so many of its last lines.
const ENDING: usize = 5;

/// The names as words of a command, in as many groups as the shell can take.
fn groups(files: &[String]) -> Vec<String> {
    let mut all = vec![String::new()];
    for file in files {
        let word = quote(file);
        if all.last().is_some_and(|last| !last.is_empty() && last.len() + word.len() > WORDS) {
            all.push(String::new());
        }
        if let Some(last) = all.last_mut() {
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(&word);
        }
    }
    all
}

fn whole(repo: &Repo, task: &Value, config: &Config, files: &[String], cwd: &Path, log: &str) -> Result<(i32, String)> {
    let (mut code, mut text) = (0, String::new());
    let words = if config.check.contains("{files}") { groups(files) } else { vec![String::new()] };
    for (at, words) in words.iter().enumerate() {
        let log = repo.home.join("logs").join(if at == 0 { format!("{log}.log") } else { format!("{log}-{at}.log") });
        let (one, said, seconds) = run(repo.caller, &config.check.replace("{files}", words), cwd, config.timeout_minutes as f64, &log, task.id(), None)?;
        text += &said;
        code = if code == 0 { one } else { code };
        repo.change(|book| {
            event(book, "check", json!({"task": task.id(), "code": one, "seconds": seconds.round()}));
            Ok(())
        })?;
    }
    Ok((code, text))
}

/// Those of these lines that fail on main too, by the project's own `again`. None: it gives no clear answer.
fn on_main(repo: &Repo, task: &Value, config: &Config, lines: &[String], clean: &Path, cwd: &Path) -> Result<Option<Vec<String>>> {
    let asked: Vec<String> = lines.iter().map(|line| line.replace(&*cwd.to_string_lossy(), "")).collect();
    let words = asked.iter().map(|line| quote(line)).collect::<Vec<_>>().join(" ");
    if !config.again.contains("{problems}") || asked.is_empty() || words.len() > WORDS || lines.iter().any(|line| DIED.is_match(line)) {
        return Ok(None);
    }
    let log = repo.home.join("logs/check-main.log");
    let (code, said, _) = run(repo.caller, &config.again.replace("{problems}", &words), clean, config.timeout_minutes as f64, &log, task.id(), None)?;
    if !(0..=128).contains(&code) || code == TIMED_OUT || CANNOT_RUN.contains(&code) {
        return Ok(None);
    }
    Ok(answers(&asked, &said, clean, false).map(|found| found.failed))
}

/// Nothing when the work in this copy, which holds all of `base`, breaks nothing. Else what it breaks.
pub(super) fn check(repo: &Repo, task: &Value, path: &Path, base: &str) -> Result<Option<String>> {
    let config = repo.config().clone();
    let files = names(repo.caller, &["diff", "--name-only", base, "HEAD"], path)?;
    if config.check.is_empty() || files.is_empty() {
        return Ok(None);
    }
    let _one = if config.queue { Some(repo.lock("check", "", Some(task))?) } else { None };
    let style = config.style.as_ref();
    let (code, text) = whole(repo, task, &config, &files, path, &format!("check-{}", task.id()))?;
    if code == 0 {
        return Ok(None);
    }
    if code == TIMED_OUT {
        return Ok(Some(format!("The check was stopped after {} minutes:\n{}", config.timeout_minutes, tail(&text, 12))));
    }
    let ours = findings(&text, path, style);
    let none = |found: &Findings| found.problems.as_object().is_none_or(|all| all.is_empty());
    if none(&ours) && !ours.style.is_empty() && !CANNOT_RUN.contains(&code) {
        return Ok(None);
    }
    // Is it main's own fault?
    let _main = repo.lock("check-main", "", Some(task))?;
    let clean = repo.slot("base");
    prepare(repo, &clean, base, false)?;
    let mine: Vec<String> = firsts(&ours.problems).map(String::from).collect();
    if let Some(old) = on_main(repo, task, &config, &mine, &clean, path)? {
        let cwd = path.to_string_lossy();
        let new: Vec<String> = mine.into_iter().filter(|line| !old.iter().any(|old| *old == line.replace(&*cwd, "").trim())).collect();
        return Ok(said(&new, &ours, &text));
    }
    let broken = CANNOT_RUN.contains(&code);
    let there: Vec<String> = files.iter().filter(|file| git_fine(repo.caller, &["cat-file", "-e", &format!("{base}:{file}")], path).is_ok_and(|found| found.status.success())).cloned().collect();
    let targeted = config.check.contains("{files}");
    let key = json!([base, config.check, if targeted { there.clone() } else { Vec::new() }]);
    let file = repo.home.join(KNOWN);
    let known: Value = std::fs::read(&file).ok().and_then(|said| serde_json::from_slice(&said).ok()).unwrap_or_default();
    let (main_code, theirs, ending) = if known["key"] == key {
        (known.int("code") as i32, known["problems"].clone(), known["ending"].clone())
    } else if targeted && there.is_empty() && !broken {
        (0, json!({}), json!([]))
    } else {
        let (main_code, text) = whole(repo, task, &config, &there, &clean, "check-main")?;
        if main_code == TIMED_OUT {
            return stop(format!("The check does not finish in {} minutes on {} itself, so nothing can land. Report that and stop.", config.timeout_minutes, repo.main));
        }
        let (found, ending) = (findings(&text, &clean, style).problems, json!(bare(&text, &clean, ENDING)));
        std::fs::write(&file, json!({"key": key, "code": main_code, "problems": found, "ending": ending}).to_string())?;
        (main_code, found, ending)
    };
    if broken && CANNOT_RUN.contains(&main_code) {
        return stop(format!("The project's check cannot run, on {} itself either (code {code}), so nothing can land:\n{}\nReport that and stop.", repo.main, tail(&text, 12)));
    }
    if none(&ours) {
        // It names no fault that could be compared. Main's own failure ends in the same words.
        let same = main_code == code && bare(&text, path, ENDING).iter().all(|line| ending.as_array().is_some_and(|all| all.contains(&json!(line))));
        return Ok(if same { None } else { Some(format!("The check fails (code {code}):\n{}", tail(&text, 30))) });
    }
    Ok(said(&added(&ours.problems, &theirs).into_iter().filter(|line| !style.is_some_and(|style| is_style(style, line))).collect::<Vec<_>>(), &ours, &text))
}

fn said(new: &[String], all: &Findings, text: &str) -> Option<String> {
    if new.is_empty() {
        return None;
    }
    let more = if new.len() > SHOWN { format!("\n  and {} more", new.len() - SHOWN) } else { String::new() };
    let lines: Vec<String> = new.iter().take(SHOWN).map(|line| format!("  {}", line.chars().take(400).collect::<String>())).collect();
    let end = if new.len() <= 3 {
        // Without what main has too, which would push out what tells why.
        let old: std::collections::HashSet<&str> = firsts(&all.problems).map(str::trim).filter(|line| !new.iter().any(|new| new.trim() == *line)).collect();
        let rest: Vec<&str> = text.lines().filter(|line| !old.contains(line.trim())).collect();
        format!("\nIts last lines:\n{}", tail(&rest.join("\n"), 25))
    } else {
        String::new()
    };
    Some(format!("The check finds what is not on main:\n{}{more}{end}", lines.join("\n")))
}
