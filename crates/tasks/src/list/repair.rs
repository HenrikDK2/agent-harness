//! Repairing the way of working: what is wrong with it, from the record alone.

use serde_json::{json, Value};

const SLOW_CHECK: f64 = 10.0 * 60.0;

use super::checks::{firsts, MAIN_PROBLEMS, TIMED_OUT};
use super::repo::{fault_task, fault_words, git, git_fine, new_task, now, Fields, Repo, CONFIG, DAY, PAGE};
use super::Result;
use super::read::{finished, tasks};
use super::claim::last;

// ---------------------------------------------------------------- repairing the way of working itself

/// A new project: how it is built is settled before any code, when a change still costs nothing.
fn research() -> String {
    format!(
        "Research before any code: how this project is built so that it stays clean and quick when it is large. Go as deep as it needs: a small script gets a few lines and no trial.
- What it will be when large, going by what the user wants, and how good projects of that kind and size are divided. Look that up, not from memory.
- Its parts, what each may use of the others, and where new things go, so that a change touches one part and many workers do not meet in the same files.
- How a small change is built and tested in seconds, also at a hundred times the size: only the changed part, one cache for all copies, a quick build for tests, the optimized one for a release only.
- Tried, not believed: the two or three best ways as small skeletons in your scratch folder, filled with made-up code to that size, one changed file timed to its test in each. The numbers decide.
The result is a short {PAGE} with the parts, the rules between them, the chosen way with its numbers, and a line \"Small change: N seconds\". The first code task builds that skeleton with its check, so say so in `done`. Ask the user only what nobody else can decide."
    )
}

/// The seconds that the project's own page allows a small change, or 0.
fn small_change(repo: &Repo) -> Result<f64> {
    let said = git_fine(repo.caller, &["show", &format!("{}:{PAGE}", repo.main)], &repo.home)?.stdout;
    let pattern = regex::Regex::new(r"(?im)^\W*small change\D{0,40}?(\d+) *(s|min)").expect("a fixed pattern");
    Ok(pattern.captures(&String::from_utf8_lossy(&said)).map_or(0.0, |found| {
        found[1].parse::<f64>().unwrap_or(0.0) * if found[2].eq_ignore_ascii_case("min") { 60.0 } else { 1.0 }
    }))
}

/// The seconds from which a check is late. It may cover many files of several tasks, so the page's time for one small change counts twice, never under a minute.
fn too_slow(repo: &Repo) -> Result<f64> {
    let said = small_change(repo)?;
    Ok(if said > 0.0 { (2.0 * said).max(60.0) } else { SLOW_CHECK })
}

/// The usual seconds of a check that passes, or of a proof, the longer of the two. 0 while fewer than three of each are known.
fn slowness(book: &Value, kinds: &[&str]) -> f64 {
    let since = now() - DAY;
    let usual = |kind: &&str| {
        let passed: Vec<f64> = book
            .list("events")
            .iter()
            .filter(|each| each.num("at") > since && each.str("kind") == *kind && !each.is("code"))
            .map(|each| each.num("seconds"))
            .collect();
        let mut passed = last(&passed, 5).to_vec();
        passed.sort_by(f64::total_cmp);
        if passed.len() >= 3 { passed[passed.len() / 2] } else { 0.0 }
    };
    kinds.iter().map(usual).fold(0.0, f64::max)
}

/// Whether a project's file is no code. A project with any other file has code, also when in doubt.
fn no_code(files: &str) -> bool {
    let pattern = regex::Regex::new(r"(^|/)\.|\.(md|rst)$|(^|/)(README|LICEN[CS]E|COPYING|NOTICE)(\.txt)?$").expect("a fixed pattern");
    files.lines().all(|name| pattern.is_match(name))
}

/// What is wrong with the way of working, from the record alone: (name, what to do about it).
fn faults(repo: &Repo, book: &Value) -> Result<Vec<(&'static str, String)>> {
    let since = now() - DAY;
    let recent: Vec<&Value> = book.list("events").iter().filter(|each| each.num("at") > since).collect();
    let of = |kind: &str| recent.iter().copied().filter(|each| each.str("kind") == kind).collect::<Vec<_>>();
    let checks = of("check");
    let all_judged = of("judged");
    let judged = last(&all_judged, 10);
    let check = slowness(book, &["check"]);
    let late = check > too_slow(repo)?;
    let usual = if late { check } else { slowness(book, &["proof"]) };
    let mut found = Vec::new();
    // Its first code brings the check.
    if no_code(&git(repo.caller, &["ls-tree", "-r", "--name-only", &repo.main], &repo.home)?) {
        if !git_fine(repo.caller, &["cat-file", "-e", &format!("{}:{PAGE}", repo.main)], &repo.home)?.status.success() {
            found.push(("new project", research()));
        }
    } else if repo.config().check.is_empty() {
        found.push(("no check", format!("This project has no check, so nothing is tested. Find how it is tested, and put that command in {CONFIG}.")));
    }
    if let Some(first) = of("main fails").last() {
        let what = match firsts(&repo.known(book)["problems"]).count() {
            0 => format!("First: {}", first.text("text")),
            count => format!("{count} {}. All of them: {}", if count == 1 { "problem" } else { "problems" }, repo.home.join(MAIN_PROBLEMS).display()),
        };
        // No problem waits for a harder one: what a repair leaves is seen at the next check, and is its next round.
        found.push(("main fails", format!(
            "{} fails its own check, so every worker meets problems they did not cause. {what}\nRepair what you can, the quick ones first, and hand that in. A part counts: what is left comes back by itself.",
            repo.main
        )));
    }
    if late || usual > SLOW_CHECK || checks.iter().filter(|each| each.int("code") == TIMED_OUT as i64).count() >= 2 {
        let what = if usual == check { "The check" } else { "A proof" };
        let long = if usual == 0.0 {
            "The check runs out of time".into()
        } else if usual < 120.0 {
            format!("{what} takes {usual:.0} seconds")
        } else {
            format!("{what} takes {:.0} minutes", usual / 60.0)
        };
        found.push(("slow check", format!("{long}, which slows every task. Find the slow part, and build and test only what {{files}} can affect.")));
    }
    if of("flaky").len() >= 2 {
        found.push(("flaky check", "The check failed and then passed on the same code. Find the test that does this and make it reliable.".into()));
    }
    let conflicts = of("conflict").len();
    if conflicts >= 4 {
        found.push(("conflicts", format!("Workers keep changing the same lines ({conflicts} conflicts in a day). Split the shared file.")));
    }
    let silent = of("silent").len();
    if silent >= 3 {
        found.push(("silent workers", format!("{silent} workers disappeared in a day. Find out why: allowance used up, crashes, or tasks that are too large.")));
    }
    if judged.len() >= 6 && judged.iter().filter(|each| !each.is("yes")).count() * 2 > judged.len() {
        found.push(("often rejected", "More than half of the finished work is rejected. Read the issues, and add the rule or proof that would have caught them earlier.".into()));
    }
    Ok(found)
}

/// Turn the worst fault into a task. One at a time, so improving never crowds out the work itself.
/// A main that fails its own check does not wait its turn, as all work meets that until it is repaired.
pub(crate) fn improve(repo: &Repo, book: &mut Value) -> Result<()> {
    let found = faults(repo, book)?;
    // A repair that nobody works on is told as main fails now. It kept the first fault of days before, which only the
    // user could decide, while hundreds of others that a worker could repair were never its task.
    if let Some((_, text)) = found.iter().find(|(name, _)| *name == "main fails").filter(|_| firsts(&repo.known(book)["problems"]).next().is_some()) {
        let words = fault_words(text);
        let open = book.list_mut("tasks").iter_mut().find(|task| task.str("fault") == "main fails" && task.str("state") == "open");
        if let Some(first) = open.and_then(|task| task.list_mut("words").first_mut()) {
            if *first != words {
                *first = words.into();
            }
        }
    }
    let flows: Vec<&Value> = tasks(book).iter().filter(|task| !task.is("style_only") && task.get("fault").is_some_and(|fault| !fault.is_null() && fault != "daily")).collect();
    let unfinished: Vec<&str> = flows.iter().filter(|task| !finished(task)).map(|task| task.str("fault")).collect();
    let mut worst = None;
    for (name, text) in found {
        if unfinished.contains(&name) || !unfinished.is_empty() && name != "main fails" {
            continue;
        }
        let last = flows.iter().rev().find(|task| task.str("fault") == name);
        if last.is_some_and(|task| task.str("state") == "dropped" || name == "new project") || name == "no check" && repo.unsaved.get() {
            continue;
        }
        let slow = if name == "slow check" { slowness(book, &["check", "proof"]) } else { 0.0 };
        if let Some(last) = last {
            // It was said once. Again only when it got much slower.
            if name == "slow check" && slow < 1.5 * last.num("usual").max(too_slow(repo)?) {
                continue;
            }
            let again = book.list("events").iter().any(|each| each.str("kind") == name && each.num("at") > last.num("closed"));
            if now() - last.num("closed") < DAY && !again {
                continue;
            }
        }
        worst = Some((name, text, slow));
        break;
    }
    match worst {
        Some(("new project", text, _)) => {
            new_task(book, &text, "", true, json!({"fault": "new project", "kind": "answer"}));
        }
        Some((name, text, slow)) => fault_task(book, name, &text)["usual"] = if slow == 0.0 { 0.into() } else { slow.into() },
        None => {}
    }
    Ok(())
}
