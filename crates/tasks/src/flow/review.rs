//! One look at a whole bundle by another provider. Only what is broken or missing fails, and only that is done again.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

use super::book::{self, branch, called, climb, find, find_mut, handing_in, item_mut, left};
use super::land::{self, Landed};
use super::worker::{release, rest_of};
use super::{builder, check, ladder, Words};
use crate::copies::git_ok;
use crate::repo::{git, git_fine, me, now, quote, short, text, Fields, Repo};
use crate::{stop, who, Result};

pub(super) fn review(repo: &Repo, words: &Words) -> Result<()> {
    let (caller, id) = (repo.caller, words.id()?);
    let task = repo.change(|book| {
        let me = me(caller, book);
        let task = find_mut(book, id)?;
        in_review(task)?;
        not_ones_own(task, &me)?;
        // Who asks once more, after its app cut its memory short, is still the same.
        if task.str("reviewer") != me || !task["looks"].is_object() {
            let app = who::mine(caller).name();
            let named = &task["named"];
            let model = match who::ran_on(caller).0 {
                none if none.is_empty() && named.str("app") == app && named.str("role") == "review" => named.text("model"),
                model => model,
            };
            task["looks"] = json!({"app": app, "model": model, "at": now()});
        }
        task["reviewer"] = me.into();
        task["named"] = Value::Null;
        Ok(task.clone())
    })?;
    let path = repo.slot(task.text("slot"));
    let base = git(caller, &["merge-base", &repo.main, "HEAD"], &path)?;
    let mut said = format!("Review bundle {} in {}. The project's check passes already, so do not run it again. To build or try something, from there: agent task build \"COMMAND\"", called(&task), quote(&text(&path)));
    for item in task.list("items").iter().filter(|item| item.str("state") == "done") {
        said += &format!("\n  {}. {}\n     The worker: {}", item.int("n"), item.str("words"), item.str("said"));
        said += &rest_of(item);
        for why in item.strs("why") {
            said += &format!("\n     An earlier try at it failed: {why}");
        }
    }
    for note in task.list("notes") {
        said += &format!("\nThe user said: {}", note.str("text"));
    }
    said += &format!(
        "\nThe change: git -C {} diff {}..HEAD\n\
         Read it once, and try out what matters most. Look for what does NOT work, or is missing of what the user asked. Something half built that runs, and belongs to no item here, is broken too. Style, names and how you would have done it fail nothing. Change nothing yourself.\n\
         Is it something to be looked at? Look at it, large shapes first. Only what is plainly wrong at a glance fails, or what the user asked for and is not there. Small differences you report, they fail nothing.\n\
         All works: agent task pass {id}\n\
         Broken or missing, with what you did and saw: agent task fail {id} N \"WHY\" [N \"WHY\"...]   All items you do not name go to {}.\n\
         Then report in a few lines and stop.",
        quote(&text(&path)),
        short(&base, 12),
        repo.main
    );
    caller.say(said);
    Ok(())
}

fn in_review(task: &Value) -> Result<()> {
    match task.str("state") {
        "review" => Ok(()),
        state => stop(format!("Bundle {} is {state}: there is nothing to review. Report that and stop.", task.id())),
    }
}

fn not_ones_own(task: &Value, me: &str) -> Result<()> {
    if !me.is_empty() && task.list("tries").iter().any(|one| one.str("who") == me) {
        return stop("You worked on this yourself, so somebody else reviews it.");
    }
    Ok(())
}

/// The bundle that this agent decides about. Held until the end, so that no other command does the same.
fn judged(repo: &Repo, id: i64) -> Result<Value> {
    let book = repo.read()?;
    let task = find(&book, id)?;
    in_review(task)?;
    not_ones_own(task, &me(repo.caller, &book))?;
    Ok(task.clone())
}

pub(super) fn pass(repo: &Repo, words: &Words) -> Result<()> {
    let id = words.id()?;
    if builder::has_job(repo, id, "settle") {
        return builder::job(repo, &["settle", &id.to_string()]); // Who asked before was stopped: the same answer.
    }
    if builder::has_job(repo, id, "fail") {
        return stop("This bundle failed its review already, and the builder is at it.");
    }
    if let (Err(_), Some(answer)) = (judged(repo, id), builder::unheard(repo, id, "settle")) {
        return builder::hear(repo, &answer);
    }
    let held = repo.lock(&format!("handin-{id}"), "This bundle is being put on main already.", None)?;
    judged(repo, id)?;
    repo.change(|book| {
        find_mut(book, id)?["passed"] = true.into();
        Ok(())
    })?;
    drop(held);
    builder::job(repo, &["settle", &id.to_string()])
}

/// `agent task land`: what passed and was held, or what nobody has room to review.
pub(super) fn land(repo: &Repo, words: &Words) -> Result<()> {
    let id = words.id()?;
    if handing_in(repo, id) && !builder::has_job(repo, id, "settle") {
        return stop("This bundle is being put on main already.");
    }
    let task = find(&repo.read()?, id)?.clone();
    if let (false, Some(answer)) = (matches!(task.str("state"), "ready" | "review"), builder::unheard(repo, id, "settle")) {
        return builder::hear(repo, &answer);
    }
    match task.str("state") {
        "ready" => {}
        "review" if ladder::dry(repo.caller).is_some() => return stop(format!("Every provider has run out of usage. Bundle {id} waits for a reviewer until one has something again. Run: agent task")),
        "review" if ladder::reviewer(repo.caller, &task).is_none() => {}
        "review" => return stop(format!("Another provider has room to review bundle {id}. Run: agent task")),
        state => return stop(format!("Bundle {id} is {state}, so it cannot land now. Run: agent task")),
    }
    builder::job(repo, &["settle", &id.to_string()])
}

/// Lands a finished bundle whose worker has ended, or says what becomes of it. Only the builder runs this.
pub(super) fn settle(repo: &Repo, id: i64) -> Result<()> {
    let _held = repo.lock(&format!("handin-{id}"), "", None)?;
    let task = find(&repo.read()?, id)?.clone();
    match task.str("state") {
        "review" | "ready" => {}
        "accepted" => return Ok(repo.caller.say(format!("Bundle {id} is on {}.", repo.main))), // The builder was stopped just after.
        state => return stop(format!("Bundle {id} is {state}, so it cannot land now. Run: agent task")),
    }
    let path = repo.slot(task.text("slot"));
    let (state, fault) = match land::finish(repo, id, &path)? {
        Landed::Yes(commit) => {
            repo.caller.say(format!("Bundle {id} is on {} as {}.", repo.main, short(&commit, 10)));
            return Ok(());
        }
        Landed::Held(why) => ("ready", why),
        // It worked before main changed, so this is no failure: the next worker goes on at the same step.
        Landed::Broken(why) => ("waiting", format!("It worked, but not together with what is on {} since. {why}", repo.main)),
    };
    repo.change(|book| {
        let task = find_mut(book, id)?;
        if !matches!(task.str("state"), "review" | "ready") {
            return Ok(()); // Dropped meanwhile.
        }
        task["state"] = state.into();
        task["fault"] = fault.as_str().into();
        if state == "waiting" {
            release(repo, task)?;
        }
        Ok(())
    })?;
    repo.caller.say(format!("Bundle {id} is not on {} yet: {fault}\nThe lead goes on from here: agent task", repo.main));
    Ok(())
}

pub(super) fn fail(repo: &Repo, words: &Words) -> Result<()> {
    let id = words.id()?;
    if builder::has_job(repo, id, "settle") || handing_in(repo, id) && !builder::has_job(repo, id, "fail") {
        return stop("This bundle is being put on main already.");
    }
    if let (Err(_), Some(answer)) = (judged(repo, id), builder::unheard(repo, id, "fail")) {
        return builder::hear(repo, &answer);
    }
    let task = judged(repo, id)?;
    named(&task, &words.given[1..])?;
    let words: Vec<&str> = ["fail"].into_iter().chain([words.at(0).trim_start_matches('#')]).chain(words.given[1..].iter().map(String::as_str)).collect();
    builder::job(repo, &words)
}

/// The items that a reviewer names, and why.
fn named(task: &Value, pairs: &[impl AsRef<str>]) -> Result<BTreeMap<i64, String>> {
    let (id, mut failed) = (task.id(), BTreeMap::new());
    if pairs.len() % 2 != 0 {
        return stop(format!("Each item needs its number and why: agent task fail {id} N \"WHY\" [N \"WHY\"...]"));
    }
    for pair in pairs.chunks(2) {
        let number: i64 = pair[0].as_ref().parse().or_else(|_| stop(format!("'{}' is no number of an item.", pair[0].as_ref())))?;
        if !book::items(task, "done").iter().any(|item| item.int("n") == number) {
            return stop(format!("Bundle {id} has no finished item {number}."));
        }
        failed.insert(number, pair[1].as_ref().to_string());
    }
    Ok(failed)
}

/// What a reviewer found broken is open again, and all else lands. Only the builder runs this.
pub(super) fn failed(repo: &Repo, id: i64, pairs: &[&str]) -> Result<()> {
    let _held = repo.lock(&format!("handin-{id}"), "", None)?;
    let task = find(&repo.read()?, id)?.clone();
    in_review(&task)?;
    let failed = named(&task, pairs)?;
    let path = repo.slot(task.text("slot"));
    let good = left(&task) - failed.len();
    let went = if good > 0 { part(repo, &task, &path, &failed)? } else { None };
    let why = failed.iter().map(|(number, why)| format!("item {number}: {why}")).collect::<Vec<_>>().join("; ");
    let asks = repo.change(|book| {
        let task = find_mut(book, id)?;
        for (number, why) in &failed {
            let item = item_mut(task, *number)?;
            item["state"] = "open".into();
            item.list_mut("why").push(why.as_str().into());
        }
        task["reviewer"] = "".into();
        release(repo, task)?;
        climb(book, id, &why)?;
        Ok(find(book, id)?.str("state") == "asking")
    })?;
    let rest = match (&went, good) {
        (Some(commit), _) => format!("The other {good} are on {} as {}.", repo.main, short(commit, 10)),
        (None, 0) => String::new(),
        (None, _) => format!("The other {good} hang together with them, so all wait."),
    };
    let next = if asks { "That was the third try: the lead asks the user." } else { "A stronger worker does them again." };
    repo.caller.say(format!("Noted. {rest} {next} Report in a few lines and stop."));
    Ok(())
}

/// Puts all but the failed items on main, where they can stand without them. What failed stays on the bundle's branch.
fn part(repo: &Repo, task: &Value, path: &Path, failed: &BTreeMap<i64, String>) -> Result<Option<String>> {
    let (caller, id) = (repo.caller, task.id());
    if land::bring_in_main(repo, task, path)?.is_some() {
        git(caller, &["merge", "--abort"], path)?;
        return Ok(None);
    }
    let whole = git(caller, &["rev-parse", "HEAD"], path)?;
    let bad: Vec<String> = task.list("items").iter().filter(|item| failed.contains_key(&item.int("n"))).flat_map(|item| item.strs("commits")).map(String::from).collect();
    // In the order in which they were made.
    let made = git(caller, &["rev-list", "--reverse", "--topo-order", "HEAD", &format!("^{}", repo.main)], path)?;
    let bad: Vec<&str> = made.lines().filter(|commit| bad.iter().any(|each| each == commit)).collect();
    git(caller, &["checkout", "-q", "--detach"], path)?;
    let back = || git(caller, &["checkout", "-q", "-f", &branch(id)], path).map(|_| None);
    for commit in bad.iter().rev() {
        if !git_ok(caller, &["revert", "--no-edit", commit], path)? {
            git_fine(caller, &["revert", "--abort"], path)?;
            return back();
        }
    }
    let base = git(caller, &["rev-parse", &repo.main], path)?;
    let mut rest = task.clone();
    for item in rest.list_mut("items") {
        if failed.contains_key(&item.int("n")) {
            item["state"] = "open".into();
            item["live"] = json!([]);
        }
    }
    if !land::has_work(&rest) || check::check(repo, &rest, path, &base)?.is_some() {
        return back();
    }
    rest["checked"] = json!([git(caller, &["rev-parse", "HEAD"], path)?, base]);
    // Others landed while this was checked.
    let _one = repo.lock("land", "", Some(task))?;
    if land::bring_in_main(repo, &rest, path)?.is_some() {
        git(caller, &["merge", "--abort"], path)?;
        return back();
    }
    let Landed::Yes(commit) = land::put_on_main(repo, &rest, path)? else { return back() };
    // The failed items go on from what is on main now.
    git(caller, &["checkout", "-q", "-B", &branch(id), &commit], path)?;
    let mut fault = String::new();
    for each in &bad {
        if !git_ok(caller, &["cherry-pick", "--allow-empty", each], path)? {
            git_fine(caller, &["cherry-pick", "--abort"], path)?;
            git(caller, &["checkout", "-q", "-B", &branch(id), &commit], path)?;
            let kept = format!("{}-earlier", branch(id));
            git(caller, &["branch", "-f", &kept, &whole], path)?;
            fault = format!("The last try's work on these items is on the branch {kept}. Take from it what is good.");
            break;
        }
    }
    repo.change(|book| {
        let task = find_mut(book, id)?;
        for item in task.list_mut("items") {
            if failed.contains_key(&item.int("n")) {
                item["commits"] = json!([]);
            } else if item.str("state") == "done" {
                item["state"] = "landed".into();
                item["landed"] = commit.as_str().into();
            }
        }
        task["fault"] = fault.as_str().into();
        Ok(())
    })?;
    Ok(Some(commit))
}
