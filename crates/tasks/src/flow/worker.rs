//! A worker takes a bundle, finishes its items one by one, and hands all of it in.

use agent_base::provider::{Provider, LENDER};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use super::book::{branch, called, climb, find, find_mut, held_by, item_mut, items, places, split, who};
use super::bundle;
use super::land::{self, Landed};
use super::{builder, check, known, ladder, Words};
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
        let book = repo.read()?;
        let task = find(&book, id)?;
        let named = if task["named"].str("app") == app && task["named"].str("role") == "implementation" { task["named"].clone() } else { ladder::worker(caller, task).named("implementation") };
        if named.str("app") == app {
            (model, effort) = (named.text("model"), named.text("effort"));
        }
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
        if task.is("held") {
            return stop(format!("The user paused bundle {id}, and lets others go on. Report that and stop."));
        }
        if free == 0 && !task.is("quick") {
            return stop("As many workers as the project allows are at work. Report that and stop: the lead starts you later.");
        }
        let slot = (1..).find(|slot| !held.contains(slot)).unwrap_or(1);
        task["slot"] = slot.into();
        task["state"] = "running".into();
        task["app"] = app.into();
        task["named"] = Value::Null;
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
    if !task.is("quick") {
        // Its $TMPDIR is that of its copy, wherever its commands start.
        let note = agent_walls::room::copy_note(repo.home.parent().unwrap_or(&repo.home), caller.var("T3CODE_THREAD_ID"), caller.var("AGENT_ID"));
        if let Some(folder) = note.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(note, task.text("slot"))?;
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
        format!("Your copy of the code: {}\nEdit there. Build or test what you changed: agent task build \"COMMAND\"   Then: agent task done {id} \"WHAT CHANGED\"   It runs the project's check and puts it on {}.", quote(&text(&path)), repo.main)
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
        if disk::give_scratch(repo, task) {
            said += "\nThe scratch files of the worker before you are in $TMPDIR.";
        }
        said += &format!(
            "\nDo the items in the order that suits you, each to the end. One builder compiles and tests for all workers, with everybody's changes at once, and tells you only of your own errors: agent task build \"COMMAND\"   It takes your copy as it is at that moment, so start it in the background and go on writing. Was it stopped, or did it take too long? Run the same again, and you get the answer. Ask for a type check, then for the one test that shows your change, and only then for the others of what you changed. What a command writes for you goes to $TMPDIR. For a picture or a measurement of speed, which the changes of others would alter: --alone. Other work still runs beside it, so for a program or a test go by the processor time that it tells. How long a build takes that does not tell, as a build cache or a daemon may do the work: let one command build old and new by turns, and compare. Never build or test in the copy itself.\n\
             Scratch files go into $TMPDIR, never straight into /tmp, which is emptied when the computer starts. It is gone when the bundle is over.\n\
             After each: agent task done {id} N \"WHAT CHANGED, AND HOW YOU SAW IT WORK\"   The last one runs the project's check, with all tests of what you touched, and hands all of it in.\n\
              Start no helpers for the work itself. Large is no reason to give up. Is an item too much for one go? Finish a first part that works by itself: agent task done {id} N \"WHAT WORKS\" --rest \"THE NEXT STEP\"...   Each step gets its own worker after you. Cannot do it? agent task stuck {id} \"WHY, AND WHAT YOU FOUND\"{}. Only the user can decide? agent task ask {id} \"QUESTION\"",
            if items(task, "open").len() > 1 { ", and only if open items rest on each other: --order N N..., the one you began first. What is finished is handed in, and each open item gets its own worker" } else { "" }
        );
    }
    said += "\nNeeds it a test? First look for one that has the setup already (agent find), and add your case there. Only if none fits, write a new one: one flow through the real program that goes through all cases, never one test for each. Two that share a setup become one. `agent harness check` refuses more than 2 new tests in a change.";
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
/// So many faults of main are named.
const FAULTS: usize = 30;

/// What every worker looked up first, each in several calls: the state of its copy and the rules of the project's folders.
fn given(repo: &Repo, path: &Path) -> Result<String> {
    let caller = repo.caller;
    let mut said = if untouched(repo, path)? {
        format!("\nYour copy is clean and equal to {}. ", repo.main)
    } else {
        format!("\nYour copy holds work already: git log --stat {}..HEAD. ", repo.main)
    };
    said += "No help, settings, git status or log have to be read first.";
    let faults = known::Main::read(repo, &git(caller, &["rev-parse", &repo.main], path)?)?.faults();
    if !faults.is_empty() {
        let more = if faults.len() > FAULTS { format!("\n  and {} more", faults.len() - FAULTS) } else { String::new() };
        said += &format!("\n{} fails with this already, so it is not yours and does not count: do not look into it.\n  {}{more}", repo.main, faults.iter().take(FAULTS).map(|line| short(line, 200)).collect::<Vec<_>>().join("\n  "));
    }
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
    if let (Err(_), Some(answer)) = (mine(repo, id), builder::unheard(repo, id, "hand-in")) {
        return builder::hear(repo, &answer);
    }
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
        task["gone"] = false.into();
        let tries = task.list("tries").len();
        if let Some(number) = number {
            let item = item_mut(task, number)?;
            item["try"] = tries.into();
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
    if let (Some(number), false) = (number, steps.is_empty()) {
        let made: Vec<i64> = items(&task, "done").iter().find(|item| item.int("n") == number).map(|item| item.list("rest").iter().filter_map(Value::as_i64).collect()).unwrap_or_default();
        disk::copy_scratch(repo, &task, &made);
    }
    if still_open(repo, &task)? {
        return Ok(());
    }
    bundle::learn(repo, id)?;
    give_in(repo, id, &path)
}

/// The builder takes it from here: it goes on also when this command, its app or the computer is stopped.
fn give_in(repo: &Repo, id: i64, path: &Path) -> Result<()> {
    let head = git(repo.caller, &["rev-parse", "HEAD"], path)?;
    builder::job(repo, &["hand-in", &id.to_string(), &head])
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

/// The program looks first, and only what it finds right costs a reviewer's time. Only the builder runs this.
pub(super) fn hand_in(repo: &Repo, id: i64) -> Result<()> {
    let caller = repo.caller;
    let handing = repo.lock(&format!("handin-{id}"), "", None)?;
    let task = find(&repo.read()?, id)?.clone();
    match task.str("state") {
        "running" => {}
        "review" => return Ok(caller.say(HANDED_IN)), // The builder was stopped just after.
        "accepted" => return Ok(caller.say(format!("On {}. Report in a few lines what changed, and stop.", repo.main))),
        state => return stop(format!("Bundle {id} is {state}, not yours to go on with. Report that and stop.")),
    }
    let path = &repo.slot(task.text("slot"));
    if still_open(repo, &task)? {
        return Ok(()); // It joined as this began.
    }
    // What passed once, or nobody can look at, goes straight on.
    let alone = task.is("quick") || task.is("passed");
    if !alone {
        usage::refresh(caller, true);
    }
    // Where everybody has run out, it waits for a reviewer.
    if alone || ladder::reviewer(caller, &task).is_none() && ladder::dry(caller).is_none() {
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
    // Held until this is in review, so that the next check takes it along.
    let (broken, checks) = check::check_held(repo, &task, path, &base)?;
    if let Some(why) = broken {
        drop(checks);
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
        task["reviewer"] = "".into(); // The one of an earlier look is no longer at it.
        event(book, "handed in", json!({"task": id}));
        Ok(())
    })?;
    drop(checks);
    caller.say(HANDED_IN);
    Ok(())
}

pub(super) fn conflict(repo: &Repo, id: i64, files: &[String]) -> String {
    format!("{} changed the same places. Edit both versions into one in your copy, then: agent task done {id}\n  {}", repo.main, files.join("\n  "))
}

const HANDED_IN: &str = "Handed in: the check passes, and a reviewer looks at it next. You are done. Report in a few lines what changed, and stop.";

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
    for note in std::fs::read_dir(repo.home.join("workers")).into_iter().flatten().flatten() {
        if std::fs::read_to_string(note.path()).is_ok_and(|slot| slot == task.text("slot")) {
            let _ = std::fs::remove_file(note.path());
        }
    }
    builder::left(repo, &task.text("slot"), task.id());
    agent_walls::room::end_left(&repo.home.join("logs"), &task.text("slot"));
    disk::keep_scratch(repo, task);
    if matches!(task.str("state"), "accepted" | "dropped") {
        disk::task_ended(repo, task);
    }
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
            bundle::too_much(book, id, &open)?;
            split(book, id, &open, chain, begun, words.at(1))
        })?;
        disk::copy_scratch(repo, find(&repo.read()?, id)?, &made);
        caller.say(format!("Each item is a bundle of its own now: {}. Their workers are told what you found, and bundle {id} goes on from what you changed. Report in a few lines and stop.", numbers(&made)));
        return Ok(());
    }
    // What is not finished goes to the first open item, and out of what is handed in.
    let head = task.str("head");
    tidy(caller, &path)?;
    save_leftovers(caller, &path, &called(&task), &branch(id))?;
    let whole = git(caller, &["rev-parse", "HEAD"], &path)?;
    bundle::learn(repo, id)?;
    let made = repo.change(|book| {
        let begun = whole != head;
        bundle::too_much(book, id, &open)?;
        let made = split(book, id, &open, chain, begun, words.at(1))?;
        if begun {
            git(caller, &["branch", "-f", &branch(made[0]), &whole], &path)?;
        }
        Ok(made)
    })?;
    if whole != head {
        git(caller, &["reset", "-q", "--hard", head], &path)?;
    }
    disk::copy_scratch(repo, &task, &made);
    caller.say(format!("Each open item is a bundle of its own now: {}. Their workers are told what you found. What you finished is handed in:", numbers(&made)));
    give_in(repo, id, &path)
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

/// Who is at this bundle now, or was named for it and never began: its app, its model, and since when.
fn at_it(task: &Value) -> Option<Value> {
    let one = match task.str("state") {
        "running" => task.list("tries").last().cloned()?,
        "review" if task.is("reviewer") => task["looks"].clone(),
        "review" if task["named"].str("role") == "review" => task["named"].clone(),
        "waiting" if task["named"].str("role") == "implementation" => task["named"].clone(),
        _ => return None,
    };
    one.is_object().then_some(one)
}

/// A worker or reviewer whose app or limit ended it did not fail. What its app has left is asked at once, so that the next
/// one goes to another, of the same size.
pub(super) fn gone(repo: &Repo, words: &Words) -> Result<()> {
    let id = words.id()?;
    if repo.worker_slot().is_some() {
        return Err(Error::Stop("Only the lead says so. Do you give up? agent task stuck".into()));
    }
    if builder::has_job(repo, id, "settle") || builder::has_job(repo, id, "fail") {
        repo.caller.say(format!("Bundle {id} was judged already, and the builder is at it. Nothing is lost."));
        return super::lead::screen(repo);
    }
    let was = at_it(find(&repo.read()?, id)?);
    let same = |task: &Value| at_it(task).map(|one| one.num("at")) == was.as_ref().map(|one| one.num("at"));
    // Who handed in and then ended did its work: only what its app has left is asked.
    let hands_in = builder::has_job(repo, id, "hand-in");
    if let Some((one, app)) = was.as_ref().and_then(|one| Some((one, Provider::named(one.str("app"))?))) {
        usage::ended(repo.caller, app, ladder::is_lent(app, one.str("model")), !hands_in && now() - one.num("at") < AT_ONCE);
    }
    if builder::has_job(repo, id, "hand-in") {
        // Its work goes on without it. Does it come back, then for the next worker (`came_back`).
        repo.change(|book| {
            let task = find_mut(book, id)?;
            if task.str("state") == "running" {
                task["gone"] = true.into();
            }
            Ok(())
        })?;
        if builder::has_job(repo, id, "hand-in") {
            repo.caller.say(format!("The builder has bundle {id}: it is checked, and goes on by itself. Nothing is lost. Something wrong with it? Then it waits for a new worker by itself."));
            return super::lead::screen(repo);
        }
    }
    // Asking takes a while. Has the bundle gone on meanwhile, then whoever is at it now is not the one that is gone.
    if !same(find(&repo.read()?, id)?) {
        return super::lead::screen(repo);
    }
    crate::checks::stop_running(repo, id);
    let fault = super::builder::take(repo, id, "hand-in");
    repo.change(|book| {
        let task = find_mut(book, id)?;
        if !same(task) {
            return Ok(());
        }
        match task.str("state") {
            "running" => {}
            "review" => {
                task["reviewer"] = "".into();
                task["named"] = Value::Null;
                return Ok(());
            }
            "waiting" if was.is_some() => {
                task["named"] = Value::Null; // It never began.
                return Ok(());
            }
            state => return stop(format!("Bundle {id} is {state}: it has no worker.")),
        }
        release(repo, task)?;
        task["state"] = "waiting".into();
        task["gone"] = false.into();
        if let Some(why) = fault.as_deref() {
            task["fault"] = why.trim().into();
        }
        event(book, "gone", json!({"task": id}));
        Ok(())
    })?;
    super::lead::screen(repo)
}

/// What was handed in is not through. Its worker mends it, or, where that one is gone, the next one. Whether nobody is there
/// to hear the answer. The minutes that the worker waited for it are not its work.
pub(super) fn came_back(repo: &Repo, id: i64, why: &str, waited: f64) -> Result<bool> {
    repo.change(|book| {
        let Ok(task) = find_mut(book, id) else { return Ok(false) };
        if task.str("state") != "running" {
            return Ok(false);
        }
        if let Some(last) = task.list_mut("tries").last_mut() {
            last["waited"] = (last.num("waited") + waited).into();
        }
        if !task.is("gone") {
            return Ok(false);
        }
        release(repo, task)?;
        task["state"] = "waiting".into();
        task["gone"] = false.into();
        task["fault"] = why.trim().into();
        event(book, "gone", json!({"task": id}));
        Ok(true)
    })
}

