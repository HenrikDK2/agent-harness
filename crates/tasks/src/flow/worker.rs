//! A worker takes a bundle, finishes its items one by one, and hands all of it in.

use agent_base::provider::{Provider, LENDER};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use super::book::{branch, called, climb, find, find_mut, held_by, item_mut, items, places, split, who};
use super::bundle;
use super::land::{self, Landed};
use super::{check, ladder, Words};
use crate::copies::{conflicts, copy_live, disk, git_ok, marked, no_link_on_the_way, prepare, save_leftovers, tidy};
use crate::landing::secret;
use crate::repo::{event, git, git_file, me, names, now, path as named, quote, short, text, Fields, Repo};
use crate::{stop, usage, who as models, Error, Result};

/// So many checks may fail in one try before a stronger worker goes on.
const CHECKS: i64 = 3;

pub(super) fn start(repo: &Repo, words: &Words) -> Result<()> {
    take(repo, words.id()?)
}

pub(super) fn take(repo: &Repo, id: i64) -> Result<()> {
    let caller = repo.caller;
    let (mut model, mut effort) = models::ran_on(caller);
    let app = models::mine(caller).name();
    // Antigravity tells no command which model runs it. Then it is the one that the lead was told to start.
    if model.is_empty() && app == LENDER.name() {
        (model, effort) = ladder::worker(caller, find(&repo.read()?, id)?).told();
    }
    let (task, fresh) = repo.change(|book| {
        let me = me(caller, book);
        let (paused, free) = (book.str("paused").to_string(), places(repo, book));
        if let Some(before) = held_by(book, find(book, id)?).map(called) {
            return stop(format!("Bundle {id} starts when {before} is done. Report that and stop."));
        }
        let held: Vec<i64> = book.list("tasks").iter().filter(|task| task.id() != id && task["slot"].is_i64()).map(|task| task.int("slot")).collect();
        let task = find_mut(book, id)?;
        match task.str("state") {
            "running" if who(task) == me => return Ok((task.clone(), false)),
            "running" => return stop(format!("Bundle {id} is at work with another worker. Report that and stop.")),
            "waiting" => {}
            state => return stop(format!("Bundle {id} is {state}, so there is nothing to start. Report that and stop.")),
        }
        if !paused.is_empty() {
            return stop(format!("The user paused all work: \"{paused}\". Report that and stop."));
        }
        if free == 0 && !task.is("quick") {
            return stop("As many workers as the project allows are at work. Report that and stop: the lead starts you later.");
        }
        let slot = (1..).find(|slot| !held.contains(slot)).unwrap_or(1);
        task["slot"] = slot.into();
        task["state"] = "running".into();
        task["app"] = app.into();
        task.list_mut("tries").push(json!({"who": me, "app": app, "model": model, "effort": effort, "at": now(), "checks": 0}));
        let task = task.clone();
        event(book, "started", json!({"task": id, "model": model, "effort": effort}));
        Ok((task, true))
    })?;
    if let Err(why) = make_copy(repo, &task) {
        if fresh {
            repo.change(|book| {
                let task = find_mut(book, id)?;
                task["state"] = "waiting".into();
                task["slot"] = Value::Null;
                task.list_mut("tries").pop();
                Ok(())
            })?;
        }
        return Err(why);
    }
    tell_work(repo, find(&repo.read()?, id)?)
}

/// The bundle's branch in the copy it was given, with main brought in. Safe to repeat.
fn make_copy(repo: &Repo, task: &Value) -> Result<()> {
    let (caller, id) = (repo.caller, task.id());
    let (path, branch) = (repo.slot(task.text("slot")), branch(id));
    if path.join(".git").exists() && git(caller, &["branch", "--show-current"], &path).is_ok_and(|open| open == branch) {
        return Ok(());
    }
    let there = git_ok(caller, &["rev-parse", "-q", "--verify", &format!("refs/heads/{branch}")], &repo.home)?;
    prepare(repo, &path, if there { &branch } else { &repo.main }, true)?;
    git(caller, &["checkout", "-q", "-B", &branch], &path)?;
    if there {
        // A conflict stays open in the copy: to solve it is a part of this try.
        land::bring_in_main(repo, task, &path)?;
    }
    let head = git(caller, &["rev-parse", "HEAD"], &path)?;
    repo.change(|book| {
        find_mut(book, id)?["head"] = head.into();
        Ok(())
    })
}

/// Something to be looked at goes from the outline to the details. Advice, not a gate: no step waits for anybody.
pub(super) fn art(repo: &Repo, _: &Words) -> Result<()> {
    repo.caller.say(include_str!("art.md").trim_end());
    Ok(())
}

/// All that the worker has to know, and the commands that it ends with.
pub(super) fn tell_work(repo: &Repo, task: &Value) -> Result<()> {
    let (caller, id) = (repo.caller, task.id());
    let path = repo.slot(task.text("slot"));
    let mut said = if task.is("quick") {
        format!("Your copy of the code: {}\nEdit there, then: agent task done {id} \"WHAT CHANGED\"   It runs the project's check and puts it on {}.", quote(&text(&path)), repo.main)
    } else {
        format!("Bundle {}. Your copy of the code, work only there: cd {}", called(task), quote(&text(&path)))
    };
    if !task.is("quick") {
        for item in task.list("items") {
            match item.str("state") {
                "open" => said += &tell_item(item),
                "done" => said += &format!("\n  {}. (done: {}) {}", item.int("n"), item.str("said"), short(item.str("words"), 200)),
                _ => {}
            }
        }
        if task.is("found") {
            said += &format!("\nAnother worker read the code for this before. What it found:\n{}", task.str("found"));
        }
        said += &given(repo, &path)?;
        said += &format!(
            "\nDo the items in the order that suits you, each to the end. Write first, compile seldom: builds and tests of all workers wait in one line, so change all that belongs together, then a type check, then only the tests of what you changed.\n\
             After each: agent task done {id} N \"WHAT CHANGED, AND HOW YOU SAW IT WORK\"   The last one runs the project's check, with all tests of what you touched, and hands all of it in.\n\
              Start no helpers for the work itself. Large is no reason to give up. Is an item too much for one go? Finish a first part that works by itself: agent task done {id} N \"WHAT WORKS\" --rest \"THE NEXT STEP\"...   Each step gets its own worker after you. Cannot do it? agent task stuck {id} \"WHY, AND WHAT YOU FOUND\"{}. Only the user can decide? agent task ask {id} \"QUESTION\"",
            if items(task, "open").len() > 1 { ", and only if open items rest on each other: --order N N..., the one you began first. What is finished is handed in, and each open item gets its own worker" } else { "" }
        );
    }
    said += "\nIs it something to be looked at (a model, a picture, an animation, a screen)? Its outline comes first, then the details: run `agent task art` before you begin.";
    let direct = repo.config().direct.join(", ");
    if !direct.is_empty() {
        let from = repo.checkout().map(|folder| text(&folder)).unwrap_or_default();
        said += &format!("\nFiles under {direct} can be edited straight in {from}, to be watched live: then name them too, `--live FILE...`.");
    }
    for failed in task.list("tries").iter().filter(|one| one.is("failed")) {
        said += &format!("\nAn earlier try failed: {}", failed.str("failed"));
    }
    if task.is("fault") {
        said += &format!("\nFirst: {}", task.str("fault"));
    }
    let open = conflicts(caller, &path)?;
    if !open.is_empty() {
        said += &format!("\nFirst: {} changed the same places. Edit both versions into one in: {}", repo.main, open.join(", "));
    }
    for note in task.list("notes") {
        said += &format!("\nThe user said: {}", note.str("text"));
    }
    caller.say(said);
    heard(repo, id)
}

/// Rules in folders of the project, up to so many characters. Beyond that only where they are.
const RULES: usize = 4000;

/// What every worker looked up first, each in several calls: the state of its copy and the rules of the project's folders.
fn given(repo: &Repo, path: &Path) -> Result<String> {
    let caller = repo.caller;
    let mut said = if untouched(repo, path)? {
        format!("\nYour copy is clean and equal to {}. ", repo.main)
    } else {
        format!("\nYour copy holds work already: git log --stat {}..HEAD. ", repo.main)
    };
    said += "No help, settings, git status or log have to be read first.";
    let files: Vec<String> = names(caller, &["ls-files"], path)?.into_iter().filter(|name| name.ends_with("/AGENTS.md")).collect();
    let texts: Vec<(String, String)> = files.iter().filter_map(|name| {
        let file = path.join(name);
        // A link is left out: it may lead anywhere.
        std::fs::symlink_metadata(&file).is_ok_and(|found| found.is_file()).then(|| std::fs::read_to_string(&file).ok().map(|text| (name.clone(), text)))?
    }).collect();
    if texts.iter().map(|(_, text)| text.len()).sum::<usize>() > RULES {
        said += &format!("\nRules for work in their folders: {}", files.join(", "));
    } else {
        for (name, text) in &texts {
            said += &format!("\n--- {name}, for work in its folder; you have read it now\n{}", text.trim());
        }
        if !texts.is_empty() {
            said += "\n---";
        }
    }
    Ok(said)
}

fn tell_item(item: &Value) -> String {
    let failed: String = item.strs("why").iter().map(|why| format!("\n     The last try at it failed: {why}")).collect();
    format!("\n  {}. {}{}{failed}", item.int("n"), item.str("words"), rest_of(item))
}

/// Where the other steps of an item are that was too large for one go.
pub(super) fn rest_of(item: &Value) -> String {
    let steps: Vec<String> = item.list("rest").iter().map(Value::to_string).collect();
    if steps.is_empty() { String::new() } else { format!("\n     Only a first part of it belongs here. The rest follows in bundle {}", steps.join(", ")) }
}

/// What the worker has been told is not told again.
fn heard(repo: &Repo, id: i64) -> Result<()> {
    repo.change(|book| {
        for note in find_mut(book, id)?.list_mut("notes") {
            note["told"] = true.into();
        }
        Ok(())
    })
}

/// The caller's own bundle and its copy.
fn mine(repo: &Repo, id: i64) -> Result<(Value, PathBuf)> {
    let book = repo.read()?;
    let task = find(&book, id)?;
    let here = repo.worker_slot().is_some_and(|slot| slot == task.int("slot"));
    if task.str("state") != "running" {
        return stop(format!("Bundle {id} is {}, not yours to go on with. Report that and stop.", task.str("state")));
    }
    if !here && who(task) != me(repo.caller, &book) {
        return stop(format!("Bundle {id} is another worker's."));
    }
    Ok((task.clone(), repo.slot(task.text("slot"))))
}

/// Which item this is about, where the worker left its number out.
fn item_of(task: &Value, number: Option<i64>, what: &str) -> Result<Option<i64>> {
    let (open, done) = (items(task, "open"), items(task, "done"));
    if let Some(number) = number {
        return match open.iter().chain(&done).any(|item| item.int("n") == number) {
            true => Ok(Some(number)),
            false => stop(format!("Item {number} is not open. Open: {}", numbers(&open))),
        };
    }
    match (&open[..], &done[..], what) {
        ([], _, "") => Ok(None),
        ([one], _, what) if !what.is_empty() => Ok(Some(one.int("n"))),
        ([], [one], _) => Ok(Some(one.int("n"))),
        _ => stop(format!("Say which item it is, and what changed: agent task done {} N \"WHAT CHANGED\"   Open: {}", task.id(), numbers(&open))),
    }
}

fn numbers(items: &[&Value]) -> String {
    if items.is_empty() { "none".into() } else { items.iter().map(|item| item.int("n").to_string()).collect::<Vec<_>>().join(", ") }
}

pub(super) fn done(repo: &Repo, words: &Words) -> Result<()> {
    let (caller, id) = (repo.caller, words.id()?);
    let (task, path) = mine(repo, id)?;
    let _held = repo.lock(&format!("finish-{}", task.text("slot")), "`done` runs for this bundle already. Wait for that one.", None)?;
    let mut rest: Vec<&str> = words.given[1..].iter().map(String::as_str).collect();
    let number: Option<i64> = rest.first().and_then(|word| word.parse().ok());
    if number.is_some() {
        rest.remove(0);
    }
    if rest.len() > 1 {
        return stop("Too many words: put the text in one pair of quotes.");
    }
    let what = rest.first().copied().unwrap_or("");
    let number = item_of(&task, number, what)?;
    if let (Some(number), true) = (number, what.is_empty()) {
        return stop(format!("Say what changed, and how you saw it work: agent task done {id} {number} \"WORDS\""));
    }
    let steps = words.all("--rest");
    if !steps.is_empty() && (number.is_none() || task.is("quick")) {
        return stop(format!("--rest goes with the item that it is the rest of: agent task done {id} N \"WHAT WORKS\" --rest \"THE NEXT STEP\"..."));
    }
    let live = take_live(repo, &path, &words.all("--live"))?;
    let message = if what.is_empty() { format!("Bundle {id}") } else { what.to_string() };
    commit(repo, &path, &message)?;
    let head = git(caller, &["rev-parse", "HEAD"], &path)?;
    // Without what main brought in, so that an item can be taken out again alone.
    let made = git(caller, &["rev-list", "--reverse", "--no-merges", "--first-parent", &format!("{}..HEAD", task.str("head"))], &path)?;
    let task = repo.change(|book| {
        let task = find_mut(book, id)?;
        task["head"] = head.as_str().into();
        task["fault"] = "".into();
        if let Some(number) = number {
            let item = item_mut(task, number)?;
            item["state"] = "done".into();
            item["said"] = what.into();
            item.list_mut("commits").extend(made.lines().map(Value::from));
            for name in &live {
                if !item.strs("live").contains(&name.as_str()) {
                    item.list_mut("live").push(name.as_str().into());
                }
            }
        }
        if let (Some(number), false) = (number, steps.is_empty()) {
            let made = bundle::rest(book, id, number, &steps)?;
            item_mut(find_mut(book, id)?, number)?.list_mut("rest").extend(made.into_iter().map(Value::from));
        }
        Ok(find(book, id)?.clone())
    })?;
    if still_open(repo, &task)? {
        return Ok(());
    }
    hand_in(repo, id, &path)
}

/// Says what is left, with what came in meanwhile. False when nothing is.
fn still_open(repo: &Repo, task: &Value) -> Result<bool> {
    let new: Vec<&Value> = task.list("notes").iter().filter(|note| !note.is("told")).collect();
    let open = items(task, "open");
    if new.is_empty() && open.is_empty() {
        return Ok(false);
    }
    let mut said = String::from("Saved.");
    for note in &new {
        said += &format!("\nThe user said: {}", note.str("text"));
    }
    if open.is_empty() {
        said += &format!("\nThen: agent task done {} N \"WHAT CHANGED\"", task.id());
    } else {
        said += " Still open:";
        said.extend(open.iter().map(|item| tell_item(item)));
    }
    repo.caller.say(said);
    heard(repo, task.id())?;
    Ok(true)
}

/// Files that the worker edited in the main checkout itself come into the copy, and are saved with the item.
fn take_live(repo: &Repo, path: &Path, given: &[String]) -> Result<Vec<String>> {
    if given.is_empty() {
        return Ok(Vec::new());
    }
    let Some(checkout) = repo.checkout() else { return stop(format!("{} is checked out nowhere, so there are no live files.", repo.main)) };
    let direct = repo.config().direct.clone();
    let mut found = Vec::new();
    for name in given {
        let full = named(name);
        let plain = full.strip_prefix(&checkout).unwrap_or(&full);
        let inside = plain.components().all(|part| matches!(part, std::path::Component::Normal(_)));
        let plain = text(plain);
        if !inside || !direct.iter().any(|folder| plain.starts_with(&format!("{}/", folder.trim_end_matches('/')))) {
            return stop(format!("{name} is no live file: only those under {} are, named from the project's folder.", if direct.is_empty() { "`direct` in .agent.toml (now empty)".into() } else { direct.join(", ") }));
        }
        found.push(plain);
    }
    no_link_on_the_way(repo, path, &found)?;
    for name in &found {
        put_live(repo, &checkout, path, name)?;
    }
    Ok(found)
}

pub(super) fn put_live(repo: &Repo, checkout: &Path, path: &Path, name: &str) -> Result<()> {
    if checkout.join(named(name)).symlink_metadata().is_ok() {
        return copy_live(checkout, path, name);
    }
    git(repo.caller, &["rm", "-q", "-f", "--ignore-unmatch", "--", name], path).map(drop)
}

/// All that changed in the copy, as one commit. Never a secret, and no half-solved conflict.
fn commit(repo: &Repo, path: &Path, message: &str) -> Result<()> {
    let caller = repo.caller;
    tidy(caller, path)?;
    let both = marked(path, &conflicts(caller, path)?);
    if !both.is_empty() {
        return stop(format!("Still in conflict: {}. Edit both versions into one, then run `done` again.", both.join(", ")));
    }
    git(caller, &["add", "-A", "--sparse"], path)?;
    let secrets: Vec<String> = names(caller, &["diff", "--cached", "--name-only", "--diff-filter=A", &repo.main], path)?.into_iter().filter(|name| secret(name)).collect();
    if !secrets.is_empty() {
        git(caller, &["reset", "-q"], path)?;
        return stop(format!("These look like secrets, and are not saved: {}. Delete them or add them to .gitignore, then run `done` again.", secrets.join(", ")));
    }
    let inside = names(caller, &["diff", "--name-only", "--ignore-submodules=untracked"], path)?;
    if !inside.is_empty() {
        return stop(format!("Not saved yet inside submodule {}: commit it there, then run `done` again.", inside.join(", ")));
    }
    if !names(caller, &["diff", "--cached", "--name-only"], path)?.is_empty() || git_file(caller, path, "MERGE_HEAD")?.exists() {
        git(caller, &["commit", "-q", "--no-verify", "--allow-empty", "-m", message], path)?;
    }
    Ok(())
}

/// The program looks first, and only what it finds right costs a reviewer's time.
fn hand_in(repo: &Repo, id: i64, path: &Path) -> Result<()> {
    let caller = repo.caller;
    let handing = repo.lock(&format!("handin-{id}"), "", None)?;
    let task = find(&repo.read()?, id)?.clone();
    if still_open(repo, &task)? {
        return Ok(()); // It joined as this began.
    }
    // What passed once, or nobody can look at, goes straight on.
    let alone = task.is("quick") || task.is("passed");
    if !alone {
        usage::refresh(caller);
    }
    let reviewer = if alone { None } else { ladder::reviewer(caller, &task) };
    if reviewer.is_none() {
        let landed = land::finish(repo, id, path)?;
        drop(handing);
        return match landed {
            Landed::Yes(commit) => {
                caller.say(format!("On {} as {}.{} {}", repo.main, short(&commit, 10), if alone { "" } else { " No other provider had room to review it." }, if task.is("quick") { "" } else { "Report in a few lines what changed, and stop." }));
                Ok(())
            }
            Landed::Held(why) => stop(format!("Finished, but not on {}: {why} Your work is kept. Report that and stop.", repo.main)),
            Landed::Broken(why) => check_failed(repo, id, &why),
        };
    }
    if let Some(files) = land::bring_in_main(repo, &task, path)? {
        return stop(conflict(repo, id, &files));
    }
    let base = git(caller, &["rev-parse", &repo.main], path)?;
    if let Some(why) = check::check(repo, &task, path, &base)? {
        return check_failed(repo, id, &why);
    }
    let head = git(caller, &["rev-parse", "HEAD"], path)?;
    repo.change(|book| {
        let task = find_mut(book, id)?;
        if task.str("state") != "running" {
            return stop(format!("Bundle {id} is {} now. Your work is kept. Report that and stop.", task.str("state")));
        }
        task["head"] = head.as_str().into();
        task["checked"] = json!([head, base]);
        task["state"] = "review".into();
        event(book, "handed in", json!({"task": id}));
        Ok(())
    })?;
    caller.say("Handed in: the check passes, and a reviewer looks at it next. You are done. Report in a few lines what changed, and stop.");
    Ok(())
}

pub(super) fn conflict(repo: &Repo, id: i64, files: &[String]) -> String {
    format!("{} changed the same places. Edit both versions into one in your copy, then: agent task done {id}\n  {}", repo.main, files.join("\n  "))
}

/// The same worker mends it, as it knows the work. After some times a stronger one does.
fn check_failed(repo: &Repo, id: i64, why: &str) -> Result<()> {
    let over = repo.change(|book| {
        let task = find_mut(book, id)?;
        let quick = task.is("quick");
        let Some(last) = task.list_mut("tries").last_mut() else { return Ok(false) };
        let checks = last.int("checks") + 1;
        last["checks"] = checks.into();
        if quick || checks < CHECKS {
            return Ok(false);
        }
        give_up(repo, book, id, &format!("the check failed {checks} times: {}", short(why, 1500)))?;
        Ok(true)
    })?;
    if over {
        return stop(format!("The check fails again:\n{why}\nThat was the last time in this try. Your work is kept, and a stronger worker goes on. Report in a few lines what you tried, and stop."));
    }
    stop(format!("{why}\nMend it, then: agent task done {id} N \"WHAT CHANGED\", N being the item it belongs to."))
}

fn give_up(repo: &Repo, book: &mut Value, id: i64, why: &str) -> Result<()> {
    release(repo, find_mut(book, id)?)?;
    climb(book, id, why)
}

/// Keeps all work on the bundle's branch and gives the copy back.
pub(super) fn release(repo: &Repo, task: &mut Value) -> Result<()> {
    if !task["slot"].is_i64() {
        return Ok(());
    }
    let (caller, path) = (repo.caller, repo.slot(task.text("slot")));
    if path.join(".git").exists() {
        tidy(caller, &path)?;
        save_leftovers(caller, &path, &called(task), &branch(task.id()))?;
        git(caller, &["checkout", "-q", "--detach"], &path)?;
    }
    agent_walls::room::end_left(&repo.home.join("logs"), &task.text("slot"));
    disk::task_ended(repo, &task.text("slot"), task);
    task["slot"] = Value::Null;
    Ok(())
}

/// Whether nothing was made in the copy yet: no commit that main lacks, and no edit.
fn untouched(repo: &Repo, path: &Path) -> Result<bool> {
    let caller = repo.caller;
    Ok(git(caller, &["rev-list", "--max-count=1", &format!("{}..HEAD", repo.main)], path)?.is_empty() && git(caller, &["status", "--porcelain"], path)?.is_empty())
}

/// The open items, those first that rest on each other, and how many these are.
fn order_of(task: &Value, given: &[String]) -> Result<(Vec<i64>, usize)> {
    let open: Vec<i64> = items(task, "open").iter().map(|item| item.int("n")).collect();
    let mut order = Vec::new();
    for word in given.iter().flat_map(|given| given.split([',', ' '])).filter(|word| !word.is_empty()) {
        match word.parse() {
            Ok(number) if open.contains(&number) && !order.contains(&number) => order.push(number),
            _ => return stop(format!("--order takes open items, each once: {}", open.iter().map(i64::to_string).collect::<Vec<_>>().join(" "))),
        }
    }
    let chain = order.len();
    order.extend(open.iter().filter(|number| !order.contains(number)).collect::<Vec<_>>());
    Ok((order, chain))
}

/// Who gives up keeps what it finished: that is checked and goes on to main, and is no failure. Each open item gets a worker
/// of its own. Only an item that was alone already, and comes back with nothing, is tried by a stronger one.
pub(super) fn stuck(repo: &Repo, words: &Words) -> Result<()> {
    let id = words.id()?;
    let (task, path) = mine(repo, id)?;
    let _held = repo.lock(&format!("finish-{}", task.text("slot")), "`done` runs for this bundle already. Wait for that one.", None)?;
    let (open, chain) = order_of(&task, &words.all("--order"))?;
    let finished = !items(&task, "done").is_empty();
    if task.is("quick") || open.is_empty() || (open.len() == 1 && !finished) {
        repo.change(|book| give_up(repo, book, id, words.at(1)))?;
        repo.caller.say("Your work is kept, and a stronger worker goes on. Report in a few lines and stop.");
        return Ok(());
    }
    let caller = repo.caller;
    let numbers = |made: &[i64]| made.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
    if !finished {
        let made = repo.change(|book| {
            let begun = !untouched(repo, &path)?;
            release(repo, find_mut(book, id)?)?;
            split(book, id, &open, chain, begun, words.at(1))
        })?;
        caller.say(format!("Each item is a bundle of its own now: {}. Their workers are told what you found, and bundle {id} goes on from what you changed. Report in a few lines and stop.", numbers(&made)));
        return Ok(());
    }
    // What is not finished goes to the first open item, and out of what is handed in.
    let head = task.str("head");
    tidy(caller, &path)?;
    save_leftovers(caller, &path, &called(&task), &branch(id))?;
    let whole = git(caller, &["rev-parse", "HEAD"], &path)?;
    let made = repo.change(|book| {
        let begun = whole != head;
        let made = split(book, id, &open, chain, begun, words.at(1))?;
        if begun {
            git(caller, &["branch", "-f", &branch(made[0]), &whole], &path)?;
        }
        Ok(made)
    })?;
    if whole != head {
        git(caller, &["reset", "-q", "--hard", head], &path)?;
    }
    caller.say(format!("Each open item is a bundle of its own now: {}. Their workers are told what you found. What you finished is handed in:", numbers(&made)));
    hand_in(repo, id, &path)
}

pub(super) fn ask(repo: &Repo, words: &Words) -> Result<()> {
    let id = words.id()?;
    mine(repo, id)?;
    repo.change(|book| {
        let task = find_mut(book, id)?;
        release(repo, task)?;
        task["state"] = "asking".into();
        task["question"] = words.at(1).into();
        Ok(())
    })?;
    repo.caller.say("The lead asks the user. Your work is kept. Report the question and stop.");
    Ok(())
}

/// Seconds. Who ends sooner, without a word, met a limit or an app that does not work.
const AT_ONCE: f64 = 300.0;

/// A worker whose app or limit ended it did not fail.
pub(super) fn gone(repo: &Repo, words: &Words) -> Result<()> {
    let id = words.id()?;
    if repo.worker_slot().is_some() {
        return Err(Error::Stop("Only the lead says so. Do you give up? agent task stuck".into()));
    }
    crate::checks::stop_running(repo, id);
    if let Some(last) = find(&repo.read()?, id)?.list("tries").last() {
        if last.str("app") == LENDER.name() && now() - last.num("at") < AT_ONCE {
            usage::failed(repo.caller, Provider::of_model(last.str("model")).is_some_and(|maker| maker != LENDER));
        }
    }
    repo.change(|book| {
        let task = find_mut(book, id)?;
        match task.str("state") {
            "running" => {}
            "review" => {
                task["reviewer"] = "".into();
                return Ok(());
            }
            state => return stop(format!("Bundle {id} is {state}: it has no worker.")),
        }
        release(repo, task)?;
        task["state"] = "waiting".into();
        event(book, "gone", json!({"task": id}));
        Ok(())
    })?;
    super::lead::screen(repo)
}

