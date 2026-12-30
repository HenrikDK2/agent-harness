//! What the user wants in the end, and how they want everything done.


use serde_json::{json, Value};

const MOST_STANDING: usize = 1000;
/// Who a standing wish is for, as `--for` says it. Kept by the wish's words, beside the list, and only when it is not for
/// all work: so a list without marks, or one written before there were any, counts as for all.
const ALL: &str = "all-work";
const LOOKED: &str = "looked-at-work";
const MANAGER: &str = "manager-only";
/// Said where a wish is written, as the manager's screen has no room for it.
const WHOM: &str = "Not for all work? agent task always NUMBER --for looked-at-work (art, screens, tasks with a picture) or manager-only (only you; also a wish about one thing, which you pass on in the words of its tasks).";

use super::real::{matched, not_to_match};
use super::repo::{words_from, Fields, Repo};
use super::setup::init;
use super::workflows::flow;
use super::{stop, Args, Result};

/// What the user wants in the end. It is kept here, so that every new manager knows it.
pub fn goal(repo: &Repo, args: &Args) -> Result<()> {
    let words = standing(repo, args)?;
    let goal = repo.change(|book| {
        if !words.is_empty() || args.reached {
            book["goal"] = words.as_str().into();
        }
        Ok(if book.is("goal") { book.text("goal") } else { "none".into() })
    })?;
    repo.caller.say(format!("The goal: {goal}"));
    Ok(())
}

/// How the user wants everything done, whoever the manager is.
pub fn always(repo: &Repo, args: &Args) -> Result<()> {
    let mut words = standing(repo, args)?;
    let mark = args.whom.as_deref();
    if mark.is_some_and(|mark| ![ALL, LOOKED, MANAGER].contains(&mark)) {
        return stop(format!("--for is {ALL}, {LOOKED} or {MANAGER}."));
    }
    // A number is a wish that is there already, to give it its mark.
    let numbered = words.parse::<usize>().ok().filter(|_| mark.is_some());
    if mark.is_some() && words.is_empty() {
        return stop("Which wish? Its words, or its number: agent task always NUMBER --for ...");
    }
    let mut new = false;
    let said = repo.change(|book| {
        let count = book.list_mut("always").len();
        if let Some(number) = args.drop {
            if number < 1 || number as usize > count {
                return stop("Which one? See the numbers: agent task always");
            }
            let gone = book.list_mut("always").remove(number as usize - 1);
            if let Some(marks) = book.get_mut("always_for").and_then(Value::as_object_mut) {
                marks.remove(gone.as_str().unwrap_or(""));
            }
        }
        if let Some(number) = numbered {
            let found = book.list_mut("always").get(number.wrapping_sub(1)).and_then(|each| each.as_str().map(String::from));
            let Some(found) = found else { return stop("Which one? See the numbers: agent task always") };
            words = found;
        } else {
            not_to_match(book, &words)?;
        }
        let kept = book.list_mut("always");
        if !words.is_empty() && !kept.iter().any(|each| each.as_str() == Some(&words)) {
            kept.push(words.as_str().into());
            new = true;
        }
        if let Some(mark) = mark {
            if !book["always_for"].is_object() {
                book["always_for"] = json!({});
            }
            if let Some(marks) = book["always_for"].as_object_mut() {
                match mark {
                    ALL => marks.remove(&words),
                    _ => marks.insert(words.clone(), mark.into()),
                };
            }
        }
        Ok(book.strs("always").iter().enumerate().map(|(at, each)| format!("{}. {}", at + 1, labelled(book, each))).collect::<Vec<_>>().join("\n"))
    })?;
    repo.caller.say(if said.is_empty() { "Nothing yet." } else { &said });
    if new && mark.is_none() {
        repo.caller.say(WHOM);
    }
    Ok(())
}

fn marked<'a>(book: &'a Value, wish: &str) -> &'a str {
    book.get("always_for").and_then(|marks| marks.get(wish)).and_then(Value::as_str).unwrap_or(ALL)
}

/// A wish as the manager reads it: with its mark, when it is not for all work.
pub fn labelled(book: &Value, wish: &str) -> String {
    match marked(book, wish) {
        LOOKED => format!("{wish}  [{LOOKED}]"),
        MANAGER => format!("{wish}  [{MANAGER}]"),
        _ => wish.to_string(),
    }
}

/// Whether someone judges it by looking: its kind is made in stages for the eye, or it has a picture to look like.
fn looked_at(task: &Value) -> bool {
    !flow(task).stages.is_empty() || !matched(task).is_empty()
}

/// The wishes that the worker and the judge of this task get, both the same.
pub fn for_task<'a>(book: &'a Value, task: &Value) -> Vec<&'a str> {
    let looked = looked_at(task);
    book.strs("always").into_iter().filter(|each| matches!(marked(book, each), ALL) || looked && marked(book, each) == LOOKED).collect()
}

/// The same wishes for the judge: each task's, said once. Those that not every listed task gets name their tasks.
pub fn for_judge(book: &Value, tasks: &[Value]) -> Option<String> {
    let mut whose: Vec<(Vec<String>, Vec<&str>)> = Vec::new();
    for wish in book.strs("always") {
        let ids: Vec<String> = tasks.iter().filter(|task| for_task(book, task).contains(&wish)).map(|task| task.id().to_string()).collect();
        if ids.is_empty() {
            continue;
        }
        match whose.iter_mut().find(|(known, _)| *known == ids) {
            Some((_, wishes)) => wishes.push(wish),
            None => whose.push((ids, vec![wish])),
        }
    }
    whose.sort_by_key(|(ids, _)| std::cmp::Reverse(ids.len()));
    let mut lines = vec![format!("The user always wants this. Work that goes against it is a no{}:", unsorted(book))];
    for (ids, wishes) in &whose {
        if ids.len() < tasks.len() {
            lines.push(format!("Only for task {}, as that is looked at:", ids.join(", ")));
        }
        lines.extend(wishes.iter().map(|each| format!("  - {each}")));
    }
    (!whose.is_empty()).then(|| lines.join("\n") + "\n")
}

/// Until the manager marks anything, a list may hold wishes that are not for those who do or judge the work.
pub fn unsorted(book: &Value) -> &'static str {
    if book.get("always_for").is_some() { "" } else { ". What is only about managers, models or reports is not for you" }
}

fn standing(repo: &Repo, args: &Args) -> Result<String> {
    let Some(words) = args.words.first() else { return Ok(String::new()) };
    if repo.worker_slot().is_some() {
        return stop("Only the manager writes down what the user wants.");
    }
    let words = words_from(repo.caller, words)?;
    if words.chars().count() > MOST_STANDING {
        return stop(format!("Every manager reads this each time, so at most {MOST_STANDING} characters. Details belong in tasks."));
    }
    if !repo.known.get() {
        init(repo, &Args::default())?;
    }
    Ok(words)
}
