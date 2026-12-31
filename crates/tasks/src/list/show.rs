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

pub fn told(repo: &Repo, args: &Args) -> Result<()> {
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
    repo.caller.say("Noted. Now run: agent task");
    Ok(())
}

pub fn show(repo: &Repo, args: &Args) -> Result<()> {
    let caller = repo.caller;
    let book = repo.glance()?;
    if args.id.is_empty() {
        let (mut said, outlines) = (String::new(), Outlines::of(&book));
        for task in tasks(&book).iter().filter(|task| !finished(task)) {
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
