//! The project's check on a worker's copy. Only what main does not already fail with counts, and style never does.

use agent_base::turn;
use serde_json::{json, Value};
use std::path::Path;

use crate::checks::{added, answers, bare, findings, firsts, is_style, run, Answers, Findings, CANNOT_RUN, DIED, TIMED_OUT, WORDS};
use crate::copies::{prepare, tail};
use crate::repo::{event, git, git_fine, names, now, quote, Config, Fields, Lock, Repo};
use crate::{stop, Result};
use super::builder;
use super::known::{self, Main};
use super::together::{self, Verdict};

/// So many lines of what is new are printed.
const SHOWN: usize = 40;
/// A failure that names no fault is known by so many of its last lines.
const ENDING: usize = 5;
/// Seconds. A shorter check does not wait for the builds of others.
const LONG: f64 = 20.0;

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

/// Whether the check takes long, or nobody knows yet.
pub(super) fn long(repo: &Repo) -> Result<bool> {
    let mut took: Vec<f64> = repo.read()?.list("events").iter().filter(|each| each.str("kind") == "check").map(|each| each.num("seconds")).collect();
    took.sort_by(f64::total_cmp);
    Ok(took.get(took.len() / 2).is_none_or(|half| *half >= LONG))
}

/// A check that takes long waits for its turn with the builds of this computer, and goes before them: finished work waits for it.
fn turn(repo: &Repo) -> Result<Option<std::fs::File>> {
    if repo.caller.var_os(turn::HAS).is_some() || !long(repo)? {
        return Ok(None);
    }
    Ok(repo.slots.parent().and_then(|caches| turn::take(&caches.join("builds"), "", None).ok().flatten()))
}

pub(super) fn whole(repo: &Repo, task: &Value, config: &Config, files: &[String], cwd: &Path, log: &str) -> Result<(i32, String)> {
    let (mut code, mut text) = (0, String::new());
    let _turn = turn(repo)?;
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

/// Which of these lines, without the folder in them, fail in the copy as it is now, by the project's own `again`. What it
/// gives no clear answer about stays open.
pub(super) fn again_on(repo: &Repo, task: &Value, config: &Config, lines: &[String], copy: &Path) -> Result<Answers> {
    let words = lines.iter().map(|line| quote(line)).collect::<Vec<_>>().join(" ");
    let none = || Ok(Answers { failed: Vec::new(), open: lines.to_vec() });
    if !config.again.contains("{problems}") || lines.is_empty() {
        return none();
    }
    // What was ended from outside names nothing to ask about, and more than a command can take goes in parts.
    let (ended, asked): (Vec<String>, Vec<String>) = lines.iter().cloned().partition(|line| DIED.is_match(line));
    if !ended.is_empty() || words.len() > WORDS && asked.len() > 1 {
        let (one, other) = asked.split_at(if words.len() > WORDS { asked.len() / 2 } else { asked.len() });
        let mut all = Answers { failed: Vec::new(), open: ended };
        for part in [one, other] {
            let said = again_on(repo, task, config, part, copy)?;
            all.failed.extend(said.failed);
            all.open.extend(said.open);
        }
        return Ok(all);
    }
    let log = repo.home.join("logs/check-again.log");
    let (code, said, _) = run(repo.caller, &config.again.replace("{problems}", &words), copy, config.timeout_minutes as f64, &log, task.id(), None)?;
    if !(0..=128).contains(&code) || code == TIMED_OUT || CANNOT_RUN.contains(&code) {
        return none();
    }
    Ok(answers(lines, &said, copy))
}

/// What a check said, and about what.
pub(super) struct Ran<'a> {
    pub code: i32,
    pub text: &'a str,
    /// The copy it ran in, and the commit that this holds.
    pub at: &'a Path,
    pub head: &'a str,
    pub base: &'a str,
    pub files: &'a [String],
}

/// What the work itself breaks.
pub(super) enum New {
    /// Nothing but what main fails with too, or what failed once and not again.
    Nothing,
    Lines(Vec<String>),
    /// It names no fault.
    Unnamed(String),
}

/// What of this main does not fail with. Main is asked only about what nobody knows of it yet.
pub(super) fn compared(repo: &Repo, task: &Value, config: &Config, ran: &Ran, ours: &Findings) -> Result<New> {
    let style = config.style.as_ref();
    let mut main = Main::read(repo, ran.base)?;
    let mine: Vec<String> = firsts(&ours.problems).map(|line| known::plain(line, ran.at)).collect();
    let unknown: Vec<String> = mine.iter().filter(|line| main.fails(line).is_none()).cloned().collect();
    let clean = repo.slot("base");
    let (mut open, mut back) = (Vec::new(), Vec::new());
    if !unknown.is_empty() {
        let _main = repo.lock("check-main", "", Some(task))?;
        main = Main::read(repo, ran.base)?; // Another check may have asked the same.
        let unknown: Vec<String> = unknown.into_iter().filter(|line| main.fails(line).is_none()).collect();
        if !unknown.is_empty() && config.again.contains("{problems}") {
            prepare(repo, &clean, ran.base, false)?;
            let said = again_on(repo, task, config, &unknown, &clean)?;
            let answered: Vec<(String, bool)> = unknown.iter().filter(|line| !said.open.contains(line)).map(|line| (line.clone(), said.failed.iter().any(|failed| known::alike(failed, line)))).collect();
            main.note(repo, &answered, None)?;
        }
        for line in unknown {
            if main.fails(&line).is_none() {
                match main.before(repo, &line)? {
                    Some(true) => {}
                    Some(false) => back.push(line), // It was mended since.
                    None => open.push(line),
                }
            }
        }
    }
    let mut new: Vec<String> = mine.iter().filter(|line| main.fails(line) == Some(false) || back.contains(line)).cloned().collect();
    // Of what the project gives no answer about one by one, a whole check of main tells. It is made once.
    if !open.is_empty() || mine.is_empty() {
        let theirs = whole_main(repo, task, config, ran, &mut main)?;
        if CANNOT_RUN.contains(&ran.code) && CANNOT_RUN.contains(&(theirs.int("code") as i32)) {
            return stop(format!("The project's check cannot run, on {} itself either (code {}), so nothing can land:\n{}\nReport that and stop.", repo.main, ran.code, tail(ran.text, 12)));
        }
        if mine.is_empty() {
            // It names no fault that could be compared. Main's own failure ends in the same words.
            let same = theirs.int("code") as i32 == ran.code && bare(ran.text, ran.at, ENDING).iter().all(|line| theirs.list("ending").contains(&json!(line)));
            return Ok(if same { New::Nothing } else { New::Unnamed(format!("The check fails (code {}):\n{}", ran.code, tail(ran.text, 30))) });
        }
        let more = added(&ours.problems, &theirs["problems"]).into_iter().filter(|line| !style.is_some_and(|style| is_style(style, line)));
        for line in more.map(|line| known::plain(&line, ran.at)) {
            let told = mine.iter().any(|one| *one == line) && !open.contains(&line);
            if !told && !new.contains(&line) {
                new.push(line);
            }
        }
    }
    // These files fail with it, so main does once they are on it.
    let stay: Vec<(String, bool)> = mine.into_iter().filter(|line| !new.contains(line)).map(|line| (line, true)).collect();
    // What fails only now and then is not broken by this.
    if !new.is_empty() {
        let again = again_on(repo, task, config, &new, ran.at)?;
        new.retain(|line| again.open.contains(line) || again.failed.iter().any(|failed| known::alike(failed, line)));
    }
    if config.again.contains("{problems}") {
        Main::read(repo, ran.head)?.note(repo, &stay, None)?;
    }
    Ok(if new.is_empty() { New::Nothing } else { New::Lines(new) })
}

/// Seconds that it is remembered that main's own check does not come to an end: that may be the computer.
const LATE: f64 = 3600.0;

/// What main itself says to the check of these files: from earlier looks, and by one at the files that nobody looked at yet.
fn whole_main(repo: &Repo, task: &Value, config: &Config, ran: &Ran, main: &mut Main) -> Result<Value> {
    let there: Vec<String> = ran.files.iter().filter(|file| git_fine(repo.caller, &["cat-file", "-e", &format!("{}:{file}", ran.base)], ran.at).is_ok_and(|found| found.status.success())).cloned().collect();
    let targeted = config.check.contains("{files}");
    if targeted && there.is_empty() && !CANNOT_RUN.contains(&ran.code) {
        return Ok(json!({"code": 0, "problems": {}, "ending": []}));
    }
    let asked = if targeted { there.clone() } else { Vec::new() };
    let _main = repo.lock("check-main", "", Some(task))?;
    *main = Main::read(repo, ran.base)?;
    let (known, left) = main.whole(repo, &config.check, &asked)?;
    let late = || stop(format!("The check does not finish in {} minutes on {} itself, so nothing can land. Report that and stop.", config.timeout_minutes, repo.main));
    if known.iter().any(|one| one.int("code") as i32 == TIMED_OUT) {
        return late();
    }
    if !known.is_empty() && left.is_empty() {
        return Ok(known::both(&known));
    }
    let there = if targeted { left.clone() } else { there };
    let clean = repo.slot("base");
    prepare(repo, &clean, ran.base, false)?;
    let (code, text) = whole(repo, task, config, &there, &clean, "check-main")?;
    if code == TIMED_OUT {
        main.note(repo, &[], Some(json!({"check": config.check, "files": left, "code": code, "until": now() + LATE})))?;
        return late();
    }
    let found = findings(&text, &clean, config.style.as_ref());
    // Where the project cannot be asked about one line, how often a fault is there counts, which `whole` tells.
    let one_by_one = config.again.contains("{problems}");
    let fails: Vec<(String, bool)> = firsts(&found.problems).filter(|_| one_by_one).map(|line| (known::plain(line, &clean), true)).collect();
    let said = json!({"check": config.check, "files": left, "code": code, "problems": found.problems, "ending": bare(&text, &clean, ENDING)});
    // Where it cannot run at all, somebody mends the computer, and it is asked again.
    main.note(repo, &fails, Some(said.clone()).filter(|_| !CANNOT_RUN.contains(&code)))?;
    Ok(known::both(&known.into_iter().chain([said]).collect::<Vec<_>>()))
}

/// Nothing when the work in this copy, which holds all of `base`, breaks nothing. Else what it breaks. Only the builder runs this.
pub(super) fn check(repo: &Repo, task: &Value, path: &Path, base: &str) -> Result<Option<String>> {
    Ok(check_held(repo, task, path, base)?.0)
}

/// The same, with the turn to check, if it took one: no other check begins until the caller has noted down what came of it.
pub(super) fn check_held(repo: &Repo, task: &Value, path: &Path, base: &str) -> Result<(Option<String>, Option<Lock>)> {
    let config = repo.config().clone();
    let files = names(repo.caller, &["diff", "--name-only", base, "HEAD"], path)?;
    if config.check.is_empty() || files.is_empty() {
        return Ok((None, None));
    }
    let head = git(repo.caller, &["rev-parse", "HEAD"], path)?;
    // What passed is known also after the builder itself was stopped.
    if together::known(repo, task.id(), &head) {
        return Ok((None, None));
    }
    // One at a time, in the builder's copy, which has compiled nearly all of it already. Never in the worker's own copy: that
    // one may be written in meanwhile, and only what is committed goes to main.
    let _waits = if config.queue { Some(together::wait(repo, task.id(), &head, base)?) } else { None };
    let one = Some(repo.lock("check", "", Some(task))?);
    let (warm, _place) = builder::place(repo)?;
    let at = warm.as_path();
    match together::check(repo, &config, task, &head, base, at)? {
        Verdict::Passed => return Ok((None, one)),
        Verdict::Broken(why) => return Ok((Some(why), one)),
        Verdict::Alone => {}
    }
    prepare(repo, at, &head, false)?;
    let (code, text) = whole(repo, task, &config, &files, at, &format!("check-{}", task.id()))?;
    let why = judged(repo, task, &config, &Ran { code, text: &text, at, head: &head, base, files: &files })?;
    let part = json!([task.id(), head]);
    let Some(why) = why.map(|why| why.replace(&*at.to_string_lossy(), &path.to_string_lossy())) else {
        mended(repo, &config, &text, at, &head, base, &files)?;
        together::passed(repo, base, vec![part])?;
        return Ok((None, one));
    };
    // Kept until the worker has it, also when the builder is stopped before that.
    if code != TIMED_OUT && !CANNOT_RUN.contains(&code) {
        together::broke(repo, vec![(part, why.clone())])?;
    }
    Ok((Some(why), one))
}

/// What main fails with and this work no longer does is remembered too: whoever brings it back has broken it.
pub(super) fn mended(repo: &Repo, config: &Config, text: &str, at: &Path, head: &str, base: &str, files: &[String]) -> Result<()> {
    if !config.again.contains("{problems}") {
        return Ok(());
    }
    let ours = findings(text, at, config.style.as_ref());
    let still: Vec<String> = firsts(&ours.problems).map(|line| known::plain(line, at)).collect();
    // What does not compile ends the check before it came to the rest.
    if still.iter().any(|line| line.starts_with("error")) {
        return Ok(());
    }
    let targeted = config.check.contains("{files}");
    let gone: Vec<(String, bool)> = Main::read(repo, base)?.seen(files, targeted).into_iter().filter(|line| !still.iter().any(|one| known::alike(one, line))).map(|line| (line, false)).collect();
    Main::read(repo, head)?.note(repo, &gone, None)
}

fn judged(repo: &Repo, task: &Value, config: &Config, ran: &Ran) -> Result<Option<String>> {
    if ran.code == 0 {
        return Ok(None);
    }
    if ran.code == TIMED_OUT {
        return Ok(Some(format!("The check was stopped after {} minutes:\n{}", config.timeout_minutes, tail(ran.text, 12))));
    }
    let ours = findings(ran.text, ran.at, config.style.as_ref());
    if ours.problems.as_object().is_none_or(|all| all.is_empty()) && !ours.style.is_empty() && !CANNOT_RUN.contains(&ran.code) {
        return Ok(None);
    }
    Ok(match compared(repo, task, config, ran, &ours)? {
        New::Nothing => None,
        New::Unnamed(why) => Some(why),
        New::Lines(new) => said(&new, &ours, ran.text, ran.at),
    })
}

/// `new` is without the folder `at` in it.
pub(super) fn said(new: &[String], all: &Findings, text: &str, at: &Path) -> Option<String> {
    if new.is_empty() {
        return None;
    }
    let more = if new.len() > SHOWN { format!("\n  and {} more", new.len() - SHOWN) } else { String::new() };
    let lines: Vec<String> = new.iter().take(SHOWN).map(|line| format!("  {}", line.chars().take(400).collect::<String>())).collect();
    let end = if new.len() <= 3 {
        // Without what main has too, which would push out what tells why.
        let old: std::collections::HashSet<&str> = firsts(&all.problems).map(str::trim).filter(|line| !new.contains(&known::plain(line, at))).collect();
        let rest: Vec<&str> = text.lines().filter(|line| !old.contains(line.trim())).collect();
        format!("\nIts last lines:\n{}", tail(&rest.join("\n"), 25))
    } else {
        String::new()
    };
    Some(format!("The check finds what is not on main:\n{}{more}{end}", lines.join("\n")))
}
