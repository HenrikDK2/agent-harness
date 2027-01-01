//! `told` and `show`: what the user has heard, and one task or all of them.


use super::judge::{evidence, shown_name};
use super::printed;
use super::repo::{failures, find, find_mut, git, me, now, short, Fields, Repo};
use super::workflows::flow;
use super::{stop, Args, Result};
use super::read::{finished, tasks};
use super::claim::last;
use super::add::waiting_for;
use super::outline::Outlines;

/// So much of a result in words stands among the rest of a task.
pub(crate) const CUT: usize = 8000;

pub fn told(repo: &Repo, args: &Args) -> Result<()> {
    let finds = match &args.add {
        Some(said) => picked(repo, args, said)?,
        None => Vec::new(),
    };
    repo.change(|book| {
        for key in &args.ids {
            let task = find_mut(book, key)?;
            if task.str("state") != "accepted" {
                return stop(format!("Task {key} is {}, not accepted. Do not tell the user it is done.", task.str("state")));
            }
            task["told"] = true.into();
        }
        let mut seen = args.ids.is_empty();
        for key in &args.ids {
            seen = seen || flow(find(book, key)?).result != "words";
        }
        if seen {
            book["reported"] = now().into();
        }
        Ok(())
    })?;
    for (from, kind, what) in finds {
        let words = format!("{what} (found by task {from}: agent task show {from})");
        let new = Args { words: vec![words], kind: Some(kind), ..Args::default() };
        match super::add::add(repo, &new) {
            // What is on the list already, or needs a word first, does not keep the others out.
            Err(super::Error::Stop(why)) => repo.caller.say(why),
            done => done?,
        }
    }
    repo.caller.say("Noted. Now run: agent task");
    Ok(())
}

/// The finds that the lead wants as tasks: whose they are, their kind and their words.
fn picked(repo: &Repo, args: &Args, said: &str) -> Result<Vec<(i64, String, String)>> {
    if args.ids.is_empty() || args.ids.len() > 1 && said.trim() != "all" {
        return stop("Numbers belong to one answer: agent task told ID --add 1,2");
    }
    let book = repo.read()?;
    let mut picked = Vec::new();
    for key in &args.ids {
        let task = find(&book, key)?;
        let finds = crate::answer::finds(task.str("message"));
        if task.str("state") != "accepted" || task.is("told") || finds.is_empty() {
            return stop(format!("Task {key} has no finds to add: they stand on your screen once."));
        }
        for at in crate::answer::chosen(said, finds.len())? {
            picked.push((task.id(), finds[at].0.clone(), finds[at].1.clone()));
        }
    }
    Ok(picked)
}

pub fn show(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let book = repo.glance()?;
    if args.id.is_empty() {
        let (mut said, outlines) = (String::new(), Outlines::of(&book));
        for task in tasks(&book).iter().filter(|task| !finished(task) && !task.is("grouped")) {
            let failed = failures(task).len();
            let failed = if failed == 0 { " ".into() } else { failed.to_string() };
            said += &format!(
                "{:>4} {:8} {failed} {}{}\n",
                task.text("id"),
                task.str("state"),
                short(Some(task.str("name")).filter(|name| !name.is_empty()).unwrap_or_else(|| task.strs("words").first().copied().unwrap_or("")), 70),
                waiting_for(&outlines, task)?
            );
        }
        let done: Vec<String> = tasks(&book).iter().filter(|task| task.str("state") == "accepted").map(|task| task.text("id")).collect();
        let done = last(&done, 40).join(", ");
        said += &format!("Accepted: {}\nPictures and results: {}", if done.is_empty() { "none" } else { &done }, repo.home.join("results.html").display());
        caller.say(said);
        return Ok(());
    }
    let task = find(&book, &args.id)?;
    if task.is("grouped") {
        caller.say(format!("Task {} is in group {}.", task.id(), task.int("grouped")));
    }
    if task.is("group") {
        caller.say(format!("Members: {}", crate::read::joined(&crate::group::members(task))));
    }
    if task.is("group_left_reason") {
        caller.say(format!("Left open: {}", task.str("group_left_reason")));
    }
    let waits = if finished(task) { String::new() } else { waiting_for(&Outlines::of(&book), task)? };
    let starts = if waits.is_empty() { String::new() } else { format!("\n  Starts{waits}") };
    // A judge that was just shown this gets only what its screen did not have.
    let who = me(caller, &book);
    let shown = task.str("state") == "judging"
        && !who.is_empty()
        && task.str("looked_by") == who
        && book.str("manager") != who
        && printed::has(caller, &book, &shown_name(task));
    let all = if shown { format!("Task {} is as your screen showed it.", task.text("id")) } else { evidence(task) };
    caller.say(format!("{}\n{all}{starts}", task.str("state").to_uppercase()));
    // A long answer is cut above.
    if flow(task).result == "words" && task.str("message").chars().count() > CUT {
        caller.say(format!("  All of the result:\n{}", task.str("message")));
    }
    for why in failures(task) {
        caller.say(format!("  Failed: {why}"));
    }
    if let Some(words) = crate::brief::said_of_gone(task) {
        caller.say(format!("  The manager, when a worker was gone: {words}"));
    }
    let id = task.text("id");
    let (own, tried) = (format!("agent-work/{id}"), format!("agent-work/{id}-"));
    let old = git(caller, &["branch", "--list", "--format=%(refname:short)"], &repo.home)?;
    let mine: Vec<&str> = old.split('\n').filter(|name| *name == own || name.starts_with(&tried)).collect();
    if !mine.is_empty() {
        caller.say(format!("  Unfinished work: {}", mine.join(" ")));
    }
    if task.is("checked") {
        caller.say(format!("  The judge looked at: {}", task.text("checked")));
    }
    Ok(())
}
